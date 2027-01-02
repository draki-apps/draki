//! Target-agnostic keyboard shortcut parsing, platform resolution, and in-app matching.
//!
//! Shared by both in-app shortcuts (Iced, GPUI, generated router runtimes) and the desktop
//! global hotkey plugin so shortcut syntax (`CmdOrCtrl+Shift+S`, `Alt+ArrowLeft`, `Escape`, `/`)
//! behaves identically across every layer and platform.

use std::fmt;
use std::str::FromStr;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::TargetPlatform;

/// Error returned when parsing a declarative keyboard shortcut string fails.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ShortcutParseError {
    #[error("shortcut string must not be empty")]
    EmptyShortcut,

    #[error("invalid shortcut `{input}`: {reason}")]
    InvalidShortcut { input: String, reason: String },
}

/// Bitmask of keyboard modifier keys for a shortcut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub struct ShortcutModifiers(u8);

impl<'de> Deserialize<'de> for ShortcutModifiers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u8::deserialize(deserializer)?;
        Ok(Self(raw & 0x0F))
    }
}

impl ShortcutModifiers {
    pub const NONE: Self = Self(0);
    pub const CONTROL: Self = Self(1 << 0);
    pub const SHIFT: Self = Self(1 << 1);
    pub const ALT: Self = Self(1 << 2);
    pub const META: Self = Self(1 << 3);

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// Supported non-modifier main keys for cross-platform shortcuts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Slash,
    Comma,
    Period,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Backquote,
}

impl KeyCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KeyA => "A",
            Self::KeyB => "B",
            Self::KeyC => "C",
            Self::KeyD => "D",
            Self::KeyE => "E",
            Self::KeyF => "F",
            Self::KeyG => "G",
            Self::KeyH => "H",
            Self::KeyI => "I",
            Self::KeyJ => "J",
            Self::KeyK => "K",
            Self::KeyL => "L",
            Self::KeyM => "M",
            Self::KeyN => "N",
            Self::KeyO => "O",
            Self::KeyP => "P",
            Self::KeyQ => "Q",
            Self::KeyR => "R",
            Self::KeyS => "S",
            Self::KeyT => "T",
            Self::KeyU => "U",
            Self::KeyV => "V",
            Self::KeyW => "W",
            Self::KeyX => "X",
            Self::KeyY => "Y",
            Self::KeyZ => "Z",
            Self::Digit0 => "0",
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::F1 => "F1",
            Self::F2 => "F2",
            Self::F3 => "F3",
            Self::F4 => "F4",
            Self::F5 => "F5",
            Self::F6 => "F6",
            Self::F7 => "F7",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F11 => "F11",
            Self::F12 => "F12",
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Escape => "Escape",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::ArrowUp => "ArrowUp",
            Self::ArrowDown => "ArrowDown",
            Self::ArrowLeft => "ArrowLeft",
            Self::ArrowRight => "ArrowRight",
            Self::Slash => "/",
            Self::Comma => ",",
            Self::Period => ".",
            Self::Minus => "-",
            Self::Equal => "=",
            Self::BracketLeft => "[",
            Self::BracketRight => "]",
            Self::Backslash => "\\",
            Self::Semicolon => ";",
            Self::Quote => "'",
            Self::Backquote => "`",
        }
    }

    /// Parses a single key name or printable ASCII key symbol (case-insensitive).
    pub fn parse_token(raw: &str) -> Option<Self> {
        if raw == " " {
            return Some(Self::Space);
        }
        let mut buf = [0u8; 16];
        let upper = ascii_upper_stack(raw.trim(), &mut buf)?;
        Self::from_upper_bytes(upper)
    }

    fn from_upper_bytes(upper: &[u8]) -> Option<Self> {
        match upper {
            b"A" | b"KEYA" => Some(Self::KeyA),
            b"B" | b"KEYB" => Some(Self::KeyB),
            b"C" | b"KEYC" => Some(Self::KeyC),
            b"D" | b"KEYD" => Some(Self::KeyD),
            b"E" | b"KEYE" => Some(Self::KeyE),
            b"F" | b"KEYF" => Some(Self::KeyF),
            b"G" | b"KEYG" => Some(Self::KeyG),
            b"H" | b"KEYH" => Some(Self::KeyH),
            b"I" | b"KEYI" => Some(Self::KeyI),
            b"J" | b"KEYJ" => Some(Self::KeyJ),
            b"K" | b"KEYK" => Some(Self::KeyK),
            b"L" | b"KEYL" => Some(Self::KeyL),
            b"M" | b"KEYM" => Some(Self::KeyM),
            b"N" | b"KEYN" => Some(Self::KeyN),
            b"O" | b"KEYO" => Some(Self::KeyO),
            b"P" | b"KEYP" => Some(Self::KeyP),
            b"Q" | b"KEYQ" => Some(Self::KeyQ),
            b"R" | b"KEYR" => Some(Self::KeyR),
            b"S" | b"KEYS" => Some(Self::KeyS),
            b"T" | b"KEYT" => Some(Self::KeyT),
            b"U" | b"KEYU" => Some(Self::KeyU),
            b"V" | b"KEYV" => Some(Self::KeyV),
            b"W" | b"KEYW" => Some(Self::KeyW),
            b"X" | b"KEYX" => Some(Self::KeyX),
            b"Y" | b"KEYY" => Some(Self::KeyY),
            b"Z" | b"KEYZ" => Some(Self::KeyZ),
            b"0" | b"DIGIT0" => Some(Self::Digit0),
            b"1" | b"DIGIT1" => Some(Self::Digit1),
            b"2" | b"DIGIT2" => Some(Self::Digit2),
            b"3" | b"DIGIT3" => Some(Self::Digit3),
            b"4" | b"DIGIT4" => Some(Self::Digit4),
            b"5" | b"DIGIT5" => Some(Self::Digit5),
            b"6" | b"DIGIT6" => Some(Self::Digit6),
            b"7" | b"DIGIT7" => Some(Self::Digit7),
            b"8" | b"DIGIT8" => Some(Self::Digit8),
            b"9" | b"DIGIT9" => Some(Self::Digit9),
            b"F1" => Some(Self::F1),
            b"F2" => Some(Self::F2),
            b"F3" => Some(Self::F3),
            b"F4" => Some(Self::F4),
            b"F5" => Some(Self::F5),
            b"F6" => Some(Self::F6),
            b"F7" => Some(Self::F7),
            b"F8" => Some(Self::F8),
            b"F9" => Some(Self::F9),
            b"F10" => Some(Self::F10),
            b"F11" => Some(Self::F11),
            b"F12" => Some(Self::F12),
            b"SPACE" => Some(Self::Space),
            b"ENTER" | b"RETURN" => Some(Self::Enter),
            b"ESCAPE" | b"ESC" => Some(Self::Escape),
            b"TAB" => Some(Self::Tab),
            b"BACKSPACE" => Some(Self::Backspace),
            b"DELETE" | b"DEL" => Some(Self::Delete),
            b"HOME" => Some(Self::Home),
            b"END" => Some(Self::End),
            b"PAGEUP" | b"PGUP" => Some(Self::PageUp),
            b"PAGEDOWN" | b"PGDN" => Some(Self::PageDown),
            b"ARROWUP" | b"UP" => Some(Self::ArrowUp),
            b"ARROWDOWN" | b"DOWN" => Some(Self::ArrowDown),
            b"ARROWLEFT" | b"LEFT" => Some(Self::ArrowLeft),
            b"ARROWRIGHT" | b"RIGHT" => Some(Self::ArrowRight),
            b"/" | b"SLASH" => Some(Self::Slash),
            b"," | b"COMMA" => Some(Self::Comma),
            b"." | b"PERIOD" => Some(Self::Period),
            b"-" | b"MINUS" => Some(Self::Minus),
            b"=" | b"EQUAL" | b"PLUS" => Some(Self::Equal),
            b"[" | b"BRACKETLEFT" => Some(Self::BracketLeft),
            b"]" | b"BRACKETRIGHT" => Some(Self::BracketRight),
            b"\\" | b"BACKSLASH" => Some(Self::Backslash),
            b";" | b"SEMICOLON" => Some(Self::Semicolon),
            b"'" | b"QUOTE" => Some(Self::Quote),
            b"`" | b"BACKQUOTE" | b"GRAVE" => Some(Self::Backquote),
            _ => None,
        }
    }

    /// Maps shifted US punctuation symbols back to their unshifted physical [`KeyCode`]
    /// when a backend reports the shifted character alongside `ShortcutModifiers::SHIFT`.
    pub fn from_shifted_symbol(raw: &str) -> Option<Self> {
        match raw {
            "?" => Some(Self::Slash),
            "<" => Some(Self::Comma),
            ">" => Some(Self::Period),
            "_" => Some(Self::Minus),
            "+" => Some(Self::Equal),
            "{" => Some(Self::BracketLeft),
            "}" => Some(Self::BracketRight),
            "|" => Some(Self::Backslash),
            ":" => Some(Self::Semicolon),
            "\"" => Some(Self::Quote),
            "~" => Some(Self::Backquote),
            "!" => Some(Self::Digit1),
            "@" => Some(Self::Digit2),
            "#" => Some(Self::Digit3),
            "$" => Some(Self::Digit4),
            "%" => Some(Self::Digit5),
            "^" => Some(Self::Digit6),
            "&" => Some(Self::Digit7),
            "*" => Some(Self::Digit8),
            "(" => Some(Self::Digit9),
            ")" => Some(Self::Digit0),
            _ => None,
        }
    }
}

/// Parsed cross-platform keyboard shortcut combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Shortcut {
    modifiers: ShortcutModifiers,
    key: KeyCode,
}

impl Shortcut {
    pub const fn new(modifiers: ShortcutModifiers, key: KeyCode) -> Self {
        Self { modifiers, key }
    }

    pub const fn modifiers(&self) -> ShortcutModifiers {
        self.modifiers
    }

    pub const fn key(&self) -> KeyCode {
        self.key
    }

    /// Parses a shortcut string using the compile-time target platform for `CmdOrCtrl` resolution.
    pub fn parse(input: &str) -> Result<Self, ShortcutParseError> {
        Self::parse_for_platform(input, TargetPlatform::current())
    }

    /// Parses a shortcut string resolving `CmdOrCtrl` / `Mod` for an explicit [`TargetPlatform`].
    pub fn parse_for_platform(
        input: &str,
        platform: TargetPlatform,
    ) -> Result<Self, ShortcutParseError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ShortcutParseError::EmptyShortcut);
        }

        let mut modifiers = ShortcutModifiers::NONE;
        let mut saw_cmd_or_ctrl = false;
        let mut saw_explicit_ctrl = false;
        let mut saw_explicit_meta = false;
        let mut key: Option<KeyCode> = None;
        let mut upper_buf = [0u8; 16];

        for raw_token in trimmed.split('+') {
            let token = raw_token.trim();
            if token.is_empty() {
                return Err(ShortcutParseError::InvalidShortcut {
                    input: input.to_string(),
                    reason: "contains an empty token between `+` separators".to_string(),
                });
            }

            if let Some(upper) = ascii_upper_stack(token, &mut upper_buf) {
                if let Some((modifier, kind)) = parse_modifier(upper, platform) {
                    if key.is_some() {
                        return Err(ShortcutParseError::InvalidShortcut {
                            input: input.to_string(),
                            reason: format!("modifier `{token}` must appear before the main key"),
                        });
                    }
                    let conflict = match kind {
                        ModifierTokenKind::CmdOrCtrl => {
                            saw_cmd_or_ctrl || saw_explicit_ctrl || saw_explicit_meta
                        }
                        ModifierTokenKind::Ctrl => saw_explicit_ctrl || saw_cmd_or_ctrl,
                        ModifierTokenKind::Meta => saw_explicit_meta || saw_cmd_or_ctrl,
                        ModifierTokenKind::Other => modifiers.contains(modifier),
                    };
                    if conflict || modifiers.contains(modifier) {
                        return Err(ShortcutParseError::InvalidShortcut {
                            input: input.to_string(),
                            reason: format!("duplicate modifier `{token}`"),
                        });
                    }
                    match kind {
                        ModifierTokenKind::CmdOrCtrl => saw_cmd_or_ctrl = true,
                        ModifierTokenKind::Ctrl => saw_explicit_ctrl = true,
                        ModifierTokenKind::Meta => saw_explicit_meta = true,
                        ModifierTokenKind::Other => {}
                    }
                    modifiers.insert(modifier);
                    continue;
                }

                if let Some(parsed_key) = KeyCode::from_upper_bytes(upper) {
                    if key.is_some() {
                        return Err(ShortcutParseError::InvalidShortcut {
                            input: input.to_string(),
                            reason: format!("multiple main keys specified (`{token}`)"),
                        });
                    }
                    key = Some(parsed_key);
                    continue;
                }
            }

            return Err(ShortcutParseError::InvalidShortcut {
                input: input.to_string(),
                reason: format!("unrecognized modifier or key `{token}`"),
            });
        }

        let main_key = key.ok_or_else(|| ShortcutParseError::InvalidShortcut {
            input: input.to_string(),
            reason: "shortcut must include a non-modifier main key".to_string(),
        })?;

        Ok(Self {
            modifiers,
            key: main_key,
        })
    }
}

impl FromStr for Shortcut {
    type Err = ShortcutParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.contains(ShortcutModifiers::META) {
            f.write_str("Meta+")?;
        }
        if self.modifiers.contains(ShortcutModifiers::CONTROL) {
            f.write_str("Ctrl+")?;
        }
        if self.modifiers.contains(ShortcutModifiers::ALT) {
            f.write_str("Alt+")?;
        }
        if self.modifiers.contains(ShortcutModifiers::SHIFT) {
            f.write_str("Shift+")?;
        }
        f.write_str(self.key.as_str())
    }
}

/// Normalized in-app key press event produced by an engine adapter (Iced or GPUI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutKeyEvent {
    pub shortcut: Shortcut,
    pub repeat: bool,
    pub captured: bool,
}

impl ShortcutKeyEvent {
    pub const fn new(shortcut: Shortcut, repeat: bool, captured: bool) -> Self {
        Self {
            shortcut,
            repeat,
            captured,
        }
    }
}

/// Platform-portable declarative in-app shortcut descriptor emitted by the Draki compiler.
///
/// Resolving `cmd_or_ctrl` against [`TargetPlatform::current`] at Rust runtime allows codegen
/// performed on one OS (e.g. macOS) to compile and run with native shortcut semantics on any
/// target OS (Linux, Windows, macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutBinding {
    pub modifiers: ShortcutModifiers,
    pub cmd_or_ctrl: bool,
    pub key: KeyCode,
    pub allow_in_input: bool,
    pub repeat: bool,
}

impl ShortcutBinding {
    pub const fn new(
        modifiers: ShortcutModifiers,
        cmd_or_ctrl: bool,
        key: KeyCode,
        allow_in_input: bool,
        repeat: bool,
    ) -> Self {
        Self {
            modifiers,
            cmd_or_ctrl,
            key,
            allow_in_input,
            repeat,
        }
    }

    /// Resolves `cmd_or_ctrl` to `META` on macOS or `CONTROL` on all other platforms.
    pub const fn resolve_for_platform(self, platform: TargetPlatform) -> Shortcut {
        let mods = if self.cmd_or_ctrl {
            let platform_mod = match platform {
                TargetPlatform::Macos => ShortcutModifiers::META,
                TargetPlatform::Linux | TargetPlatform::Windows | TargetPlatform::Wasm => {
                    ShortcutModifiers::CONTROL
                }
            };
            self.modifiers.union(platform_mod)
        } else {
            self.modifiers
        };
        Shortcut::new(mods, self.key)
    }

    /// Resolves `cmd_or_ctrl` for the current target platform.
    pub const fn resolve(self) -> Shortcut {
        self.resolve_for_platform(TargetPlatform::current())
    }

    /// Returns `true` if `shortcut` matches this binding's resolved modifiers and key.
    pub fn matches_key(self, shortcut: Shortcut) -> bool {
        self.matches_key_for_platform(shortcut, TargetPlatform::current())
    }

    /// Returns `true` if `shortcut` matches this binding for an explicit [`TargetPlatform`].
    pub fn matches_key_for_platform(self, shortcut: Shortcut, platform: TargetPlatform) -> bool {
        self.resolve_for_platform(platform) == shortcut
    }

    /// Returns `true` if `event` triggers this binding given whether a text input has focus.
    pub fn matches_event(self, event: ShortcutKeyEvent, input_focused: bool) -> bool {
        self.matches_event_for_platform(event, input_focused, TargetPlatform::current())
    }

    /// Platform-explicit counterpart to [`Self::matches_event`] for deterministic testing.
    pub fn matches_event_for_platform(
        self,
        event: ShortcutKeyEvent,
        input_focused: bool,
        platform: TargetPlatform,
    ) -> bool {
        if event.repeat && !self.repeat {
            return false;
        }
        if (input_focused || event.captured) && !self.allow_in_input {
            return false;
        }
        self.matches_key_for_platform(event.shortcut, platform)
    }
}

#[inline]
fn ascii_upper_stack<'a>(token: &str, buf: &'a mut [u8; 16]) -> Option<&'a [u8]> {
    let bytes = token.as_bytes();
    if bytes.is_empty() || bytes.len() > buf.len() {
        return None;
    }
    for (dst, &src) in buf[..bytes.len()].iter_mut().zip(bytes) {
        *dst = src.to_ascii_uppercase();
    }
    Some(&buf[..bytes.len()])
}

enum ModifierTokenKind {
    CmdOrCtrl,
    Ctrl,
    Meta,
    Other,
}

fn parse_modifier(
    upper: &[u8],
    platform: TargetPlatform,
) -> Option<(ShortcutModifiers, ModifierTokenKind)> {
    match upper {
        b"CMD" | b"COMMAND" | b"SUPER" | b"META" => {
            Some((ShortcutModifiers::META, ModifierTokenKind::Meta))
        }
        b"CTRL" | b"CONTROL" => Some((ShortcutModifiers::CONTROL, ModifierTokenKind::Ctrl)),
        b"ALT" | b"OPTION" => Some((ShortcutModifiers::ALT, ModifierTokenKind::Other)),
        b"SHIFT" => Some((ShortcutModifiers::SHIFT, ModifierTokenKind::Other)),
        b"CMDORCTRL" | b"COMMANDORCONTROL" | b"CMDORCONTROL" | b"COMMANDORCTRL" | b"MOD" => {
            let resolved = match platform {
                TargetPlatform::Macos => ShortcutModifiers::META,
                TargetPlatform::Linux | TargetPlatform::Windows | TargetPlatform::Wasm => {
                    ShortcutModifiers::CONTROL
                }
            };
            Some((resolved, ModifierTokenKind::CmdOrCtrl))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_aliases_navigation_and_punctuation_keys() {
        let mac = Shortcut::parse_for_platform("CmdOrCtrl+Shift+K", TargetPlatform::Macos).unwrap();
        assert_eq!(
            mac,
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK
            )
        );
        assert_eq!(mac.to_string(), "Meta+Shift+K");

        let linux = Shortcut::parse_for_platform("Mod+Slash", TargetPlatform::Linux).unwrap();
        assert_eq!(
            linux,
            Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::Slash)
        );
        assert_eq!(linux.to_string(), "Ctrl+/");

        let cases = [
            ("Delete", KeyCode::Delete, "Delete"),
            ("Del", KeyCode::Delete, "Delete"),
            ("Home", KeyCode::Home, "Home"),
            ("End", KeyCode::End, "End"),
            ("PageUp", KeyCode::PageUp, "PageUp"),
            ("PageDown", KeyCode::PageDown, "PageDown"),
            ("Ctrl+/", KeyCode::Slash, "Ctrl+/"),
            ("Ctrl+,", KeyCode::Comma, "Ctrl+,"),
            ("Ctrl+.", KeyCode::Period, "Ctrl+."),
            ("Ctrl+-", KeyCode::Minus, "Ctrl+-"),
            ("Ctrl+=", KeyCode::Equal, "Ctrl+="),
            ("Ctrl+Plus", KeyCode::Equal, "Ctrl+="),
            ("Ctrl+[", KeyCode::BracketLeft, "Ctrl+["),
            ("Ctrl+]", KeyCode::BracketRight, "Ctrl+]"),
            ("Ctrl+\\", KeyCode::Backslash, "Ctrl+\\"),
            ("Ctrl+;", KeyCode::Semicolon, "Ctrl+;"),
            ("Ctrl+'", KeyCode::Quote, "Ctrl+'"),
            ("Ctrl+`", KeyCode::Backquote, "Ctrl+`"),
        ];
        for (input, expected_key, expected_display) in cases {
            let parsed = Shortcut::parse_for_platform(input, TargetPlatform::Linux)
                .unwrap_or_else(|e| panic!("failed to parse `{input}`: {e}"));
            assert_eq!(parsed.key(), expected_key);
            assert_eq!(parsed.to_string(), expected_display);
            assert_eq!(
                Shortcut::parse_for_platform(&parsed.to_string(), TargetPlatform::Linux).unwrap(),
                parsed
            );
        }
    }

    #[test]
    fn shortcut_binding_resolves_cmd_or_ctrl_per_platform_and_respects_guards() {
        let binding =
            ShortcutBinding::new(ShortcutModifiers::SHIFT, true, KeyCode::KeyP, false, false);

        let mac_press = ShortcutKeyEvent::new(
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyP,
            ),
            false,
            false,
        );
        let linux_press = ShortcutKeyEvent::new(
            Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyP,
            ),
            false,
            false,
        );

        assert!(binding.matches_event_for_platform(mac_press, false, TargetPlatform::Macos));
        assert!(!binding.matches_event_for_platform(linux_press, false, TargetPlatform::Macos));
        assert!(binding.matches_event_for_platform(linux_press, false, TargetPlatform::Linux));
        assert!(!binding.matches_event_for_platform(mac_press, false, TargetPlatform::Linux));

        // Suppressed when input is focused or widget captured the key unless allow_in_input is true.
        assert!(!binding.matches_event_for_platform(linux_press, true, TargetPlatform::Linux));
        let captured = ShortcutKeyEvent::new(linux_press.shortcut, false, true);
        assert!(!binding.matches_event_for_platform(captured, false, TargetPlatform::Linux));

        // Suppressed on key repeat unless repeat is true.
        let repeated = ShortcutKeyEvent::new(linux_press.shortcut, true, false);
        assert!(!binding.matches_event_for_platform(repeated, false, TargetPlatform::Linux));

        // Windows & Wasm resolve CmdOrCtrl to CONTROL.
        assert!(binding.matches_event_for_platform(linux_press, false, TargetPlatform::Windows));
        assert!(binding.matches_event_for_platform(linux_press, false, TargetPlatform::Wasm));

        // Extra modifier or wrong key must never match.
        let extra_alt = ShortcutKeyEvent::new(
            Shortcut::new(
                ShortcutModifiers::CONTROL
                    .union(ShortcutModifiers::SHIFT)
                    .union(ShortcutModifiers::ALT),
                KeyCode::KeyP,
            ),
            false,
            false,
        );
        assert!(!binding.matches_event_for_platform(extra_alt, false, TargetPlatform::Linux));
        let wrong_key = ShortcutKeyEvent::new(
            Shortcut::new(
                ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
                KeyCode::KeyK,
            ),
            false,
            false,
        );
        assert!(!binding.matches_event_for_platform(wrong_key, false, TargetPlatform::Linux));

        // Asymmetric guards: allow_in_input=true must still reject repeat when repeat=false.
        let in_input_no_repeat =
            ShortcutBinding::new(ShortcutModifiers::NONE, false, KeyCode::Escape, true, false);
        let esc_once = ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Escape),
            false,
            true,
        );
        let esc_repeat = ShortcutKeyEvent::new(esc_once.shortcut, true, false);
        assert!(in_input_no_repeat.matches_event_for_platform(
            esc_once,
            true,
            TargetPlatform::Linux
        ));
        assert!(!in_input_no_repeat.matches_event_for_platform(
            esc_repeat,
            false,
            TargetPlatform::Linux
        ));

        // Asymmetric guards: repeat=true must still reject focused/captured inputs when allow_in_input=false.
        let repeat_no_input = ShortcutBinding::new(
            ShortcutModifiers::NONE,
            false,
            KeyCode::ArrowDown,
            false,
            true,
        );
        let down_repeat = ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::ArrowDown),
            true,
            false,
        );
        assert!(repeat_no_input.matches_event_for_platform(
            down_repeat,
            false,
            TargetPlatform::Linux
        ));
        assert!(!repeat_no_input.matches_event_for_platform(
            down_repeat,
            true,
            TargetPlatform::Linux
        ));
        assert!(!repeat_no_input.matches_event_for_platform(
            ShortcutKeyEvent::new(down_repeat.shortcut, true, true),
            false,
            TargetPlatform::Linux
        ));

        let permissive =
            ShortcutBinding::new(ShortcutModifiers::NONE, false, KeyCode::Escape, true, true);
        assert!(permissive.matches_event_for_platform(
            ShortcutKeyEvent::new(esc_once.shortcut, true, true),
            true,
            TargetPlatform::Linux
        ));
    }

    #[test]
    fn maps_space_token_and_shifted_symbols() {
        assert_eq!(KeyCode::parse_token(" "), Some(KeyCode::Space));
        assert_eq!(KeyCode::parse_token("  "), None);
        assert_eq!(KeyCode::from_shifted_symbol("?"), Some(KeyCode::Slash));
        assert_eq!(KeyCode::from_shifted_symbol("+"), Some(KeyCode::Equal));
        assert_eq!(KeyCode::from_shifted_symbol("!"), Some(KeyCode::Digit1));
        assert_eq!(KeyCode::from_shifted_symbol(")"), Some(KeyCode::Digit0));
        assert_eq!(KeyCode::from_shifted_symbol("/"), None);
        assert_eq!(KeyCode::from_shifted_symbol("a"), None);
    }

    #[test]
    fn rejects_empty_and_malformed_shortcuts() {
        for empty in ["", "   "] {
            assert_eq!(
                Shortcut::parse_for_platform(empty, TargetPlatform::Macos),
                Err(ShortcutParseError::EmptyShortcut)
            );
        }

        let cases = [
            ("Ctrl+Shift", TargetPlatform::Macos, "non-modifier main key"),
            (
                "Ctrl+Control+A",
                TargetPlatform::Macos,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Cmd+S",
                TargetPlatform::Macos,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Cmd+S",
                TargetPlatform::Linux,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Ctrl+S",
                TargetPlatform::Macos,
                "duplicate modifier",
            ),
            (
                "CmdOrCtrl+Ctrl+S",
                TargetPlatform::Linux,
                "duplicate modifier",
            ),
            ("Ctrl+A+B", TargetPlatform::Macos, "multiple main keys"),
            (
                "Ctrl+A+Shift",
                TargetPlatform::Macos,
                "must appear before the main key",
            ),
            ("Ctrl++A", TargetPlatform::Macos, "empty token"),
            ("+A", TargetPlatform::Macos, "empty token"),
            ("Ctrl+A+", TargetPlatform::Macos, "empty token"),
            (
                "Ctrl+UnknownKey",
                TargetPlatform::Macos,
                "unrecognized modifier or key",
            ),
        ];
        for (invalid, platform, expected_reason) in cases {
            match Shortcut::parse_for_platform(invalid, platform) {
                Err(ShortcutParseError::InvalidShortcut { input, reason }) => {
                    assert_eq!(input, invalid);
                    assert!(
                        reason.contains(expected_reason),
                        "unexpected reason for `{invalid}` on {platform:?}: {reason}"
                    );
                }
                other => panic!(
                    "expected InvalidShortcut({expected_reason}) for `{invalid}` on {platform:?}, got {other:?}"
                ),
            }
        }
    }

    #[test]
    fn shortcut_modifiers_deserialize_masks_unknown_bits() {
        let mods: ShortcutModifiers = serde_json::from_str("255").expect("deserialize");
        assert_eq!(mods, ShortcutModifiers(0x0F));
        assert!(mods.contains(ShortcutModifiers::CONTROL));
        assert!(mods.contains(ShortcutModifiers::SHIFT));
        assert!(mods.contains(ShortcutModifiers::ALT));
        assert!(mods.contains(ShortcutModifiers::META));
        let clean: ShortcutModifiers = serde_json::from_str("2").expect("shift");
        assert_eq!(clean, ShortcutModifiers::SHIFT);
    }
}
