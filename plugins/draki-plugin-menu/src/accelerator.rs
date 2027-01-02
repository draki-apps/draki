use std::fmt;
use std::str::FromStr;

use draki_runtime::{KeyCode, Shortcut, ShortcutModifiers, ShortcutParseError, TargetPlatform};
use serde::{Deserialize, Deserializer, Serialize};

use crate::MenuError;
use crate::config::is_bidi_override;

/// Maximum permitted byte length for a menu accelerator string.
pub const MAX_ACCELERATOR_BYTES: usize = 128;

/// Bitmask of keyboard modifier keys for a menu accelerator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub struct AcceleratorModifiers(u8);

impl AcceleratorModifiers {
    const ALL_MASK: u8 = Self::CONTROL.0 | Self::SHIFT.0 | Self::ALT.0 | Self::META.0;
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

/// Supported non-modifier primary keys for cross-platform menu accelerators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AcceleratorKey {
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
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Minus,
    Equal,
    Comma,
    Period,
    Slash,
    Backslash,
    BracketLeft,
    BracketRight,
    Semicolon,
    Quote,
    Backquote,
}

impl AcceleratorKey {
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
            Self::Insert => "Insert",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::ArrowUp => "ArrowUp",
            Self::ArrowDown => "ArrowDown",
            Self::ArrowLeft => "ArrowLeft",
            Self::ArrowRight => "ArrowRight",
            Self::Minus => "Minus",
            Self::Equal => "Equal",
            Self::Comma => "Comma",
            Self::Period => "Period",
            Self::Slash => "Slash",
            Self::Backslash => "Backslash",
            Self::BracketLeft => "BracketLeft",
            Self::BracketRight => "BracketRight",
            Self::Semicolon => "Semicolon",
            Self::Quote => "Quote",
            Self::Backquote => "Backquote",
        }
    }

    const fn from_runtime_key(key: KeyCode) -> Self {
        match key {
            KeyCode::KeyA => Self::KeyA,
            KeyCode::KeyB => Self::KeyB,
            KeyCode::KeyC => Self::KeyC,
            KeyCode::KeyD => Self::KeyD,
            KeyCode::KeyE => Self::KeyE,
            KeyCode::KeyF => Self::KeyF,
            KeyCode::KeyG => Self::KeyG,
            KeyCode::KeyH => Self::KeyH,
            KeyCode::KeyI => Self::KeyI,
            KeyCode::KeyJ => Self::KeyJ,
            KeyCode::KeyK => Self::KeyK,
            KeyCode::KeyL => Self::KeyL,
            KeyCode::KeyM => Self::KeyM,
            KeyCode::KeyN => Self::KeyN,
            KeyCode::KeyO => Self::KeyO,
            KeyCode::KeyP => Self::KeyP,
            KeyCode::KeyQ => Self::KeyQ,
            KeyCode::KeyR => Self::KeyR,
            KeyCode::KeyS => Self::KeyS,
            KeyCode::KeyT => Self::KeyT,
            KeyCode::KeyU => Self::KeyU,
            KeyCode::KeyV => Self::KeyV,
            KeyCode::KeyW => Self::KeyW,
            KeyCode::KeyX => Self::KeyX,
            KeyCode::KeyY => Self::KeyY,
            KeyCode::KeyZ => Self::KeyZ,
            KeyCode::Digit0 => Self::Digit0,
            KeyCode::Digit1 => Self::Digit1,
            KeyCode::Digit2 => Self::Digit2,
            KeyCode::Digit3 => Self::Digit3,
            KeyCode::Digit4 => Self::Digit4,
            KeyCode::Digit5 => Self::Digit5,
            KeyCode::Digit6 => Self::Digit6,
            KeyCode::Digit7 => Self::Digit7,
            KeyCode::Digit8 => Self::Digit8,
            KeyCode::Digit9 => Self::Digit9,
            KeyCode::F1 => Self::F1,
            KeyCode::F2 => Self::F2,
            KeyCode::F3 => Self::F3,
            KeyCode::F4 => Self::F4,
            KeyCode::F5 => Self::F5,
            KeyCode::F6 => Self::F6,
            KeyCode::F7 => Self::F7,
            KeyCode::F8 => Self::F8,
            KeyCode::F9 => Self::F9,
            KeyCode::F10 => Self::F10,
            KeyCode::F11 => Self::F11,
            KeyCode::F12 => Self::F12,
            KeyCode::Space => Self::Space,
            KeyCode::Enter => Self::Enter,
            KeyCode::Escape => Self::Escape,
            KeyCode::Tab => Self::Tab,
            KeyCode::Backspace => Self::Backspace,
            KeyCode::Delete => Self::Delete,
            KeyCode::Home => Self::Home,
            KeyCode::End => Self::End,
            KeyCode::PageUp => Self::PageUp,
            KeyCode::PageDown => Self::PageDown,
            KeyCode::ArrowUp => Self::ArrowUp,
            KeyCode::ArrowDown => Self::ArrowDown,
            KeyCode::ArrowLeft => Self::ArrowLeft,
            KeyCode::ArrowRight => Self::ArrowRight,
            KeyCode::Minus => Self::Minus,
            KeyCode::Equal => Self::Equal,
            KeyCode::Comma => Self::Comma,
            KeyCode::Period => Self::Period,
            KeyCode::Slash => Self::Slash,
            KeyCode::Backslash => Self::Backslash,
            KeyCode::BracketLeft => Self::BracketLeft,
            KeyCode::BracketRight => Self::BracketRight,
            KeyCode::Semicolon => Self::Semicolon,
            KeyCode::Quote => Self::Quote,
            KeyCode::Backquote => Self::Backquote,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_muda_code(self) -> muda::accelerator::Code {
        use muda::accelerator::Code;
        match self {
            Self::KeyA => Code::KeyA,
            Self::KeyB => Code::KeyB,
            Self::KeyC => Code::KeyC,
            Self::KeyD => Code::KeyD,
            Self::KeyE => Code::KeyE,
            Self::KeyF => Code::KeyF,
            Self::KeyG => Code::KeyG,
            Self::KeyH => Code::KeyH,
            Self::KeyI => Code::KeyI,
            Self::KeyJ => Code::KeyJ,
            Self::KeyK => Code::KeyK,
            Self::KeyL => Code::KeyL,
            Self::KeyM => Code::KeyM,
            Self::KeyN => Code::KeyN,
            Self::KeyO => Code::KeyO,
            Self::KeyP => Code::KeyP,
            Self::KeyQ => Code::KeyQ,
            Self::KeyR => Code::KeyR,
            Self::KeyS => Code::KeyS,
            Self::KeyT => Code::KeyT,
            Self::KeyU => Code::KeyU,
            Self::KeyV => Code::KeyV,
            Self::KeyW => Code::KeyW,
            Self::KeyX => Code::KeyX,
            Self::KeyY => Code::KeyY,
            Self::KeyZ => Code::KeyZ,
            Self::Digit0 => Code::Digit0,
            Self::Digit1 => Code::Digit1,
            Self::Digit2 => Code::Digit2,
            Self::Digit3 => Code::Digit3,
            Self::Digit4 => Code::Digit4,
            Self::Digit5 => Code::Digit5,
            Self::Digit6 => Code::Digit6,
            Self::Digit7 => Code::Digit7,
            Self::Digit8 => Code::Digit8,
            Self::Digit9 => Code::Digit9,
            Self::F1 => Code::F1,
            Self::F2 => Code::F2,
            Self::F3 => Code::F3,
            Self::F4 => Code::F4,
            Self::F5 => Code::F5,
            Self::F6 => Code::F6,
            Self::F7 => Code::F7,
            Self::F8 => Code::F8,
            Self::F9 => Code::F9,
            Self::F10 => Code::F10,
            Self::F11 => Code::F11,
            Self::F12 => Code::F12,
            Self::Space => Code::Space,
            Self::Enter => Code::Enter,
            Self::Escape => Code::Escape,
            Self::Tab => Code::Tab,
            Self::Backspace => Code::Backspace,
            Self::Delete => Code::Delete,
            Self::Insert => Code::Insert,
            Self::Home => Code::Home,
            Self::End => Code::End,
            Self::PageUp => Code::PageUp,
            Self::PageDown => Code::PageDown,
            Self::ArrowUp => Code::ArrowUp,
            Self::ArrowDown => Code::ArrowDown,
            Self::ArrowLeft => Code::ArrowLeft,
            Self::ArrowRight => Code::ArrowRight,
            Self::Minus => Code::Minus,
            Self::Equal => Code::Equal,
            Self::Comma => Code::Comma,
            Self::Period => Code::Period,
            Self::Slash => Code::Slash,
            Self::Backslash => Code::Backslash,
            Self::BracketLeft => Code::BracketLeft,
            Self::BracketRight => Code::BracketRight,
            Self::Semicolon => Code::Semicolon,
            Self::Quote => Code::Quote,
            Self::Backquote => Code::Backquote,
        }
    }
}

/// Validated keyboard accelerator bound to a native menu item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Accelerator {
    modifiers: AcceleratorModifiers,
    key: AcceleratorKey,
}

impl Accelerator {
    pub const fn new(modifiers: AcceleratorModifiers, key: AcceleratorKey) -> Self {
        Self { modifiers, key }
    }

    pub const fn modifiers(&self) -> AcceleratorModifiers {
        self.modifiers
    }

    pub const fn key(&self) -> AcceleratorKey {
        self.key
    }

    /// Parses an accelerator string using the compile-time target platform for `CmdOrCtrl`.
    pub fn parse(input: &str) -> Result<Self, MenuError> {
        Self::parse_for_platform(input, TargetPlatform::current())
    }

    /// Parses an accelerator string resolving `CmdOrCtrl` for an explicit [`TargetPlatform`].
    ///
    /// Rejects embedded control characters, bidi overrides, and oversized inputs before delegating
    /// modifier and key grammar validation to [`draki_runtime::Shortcut::parse_for_platform`]
    /// (with additional support for the native menu `Insert` / `Ins` key).
    pub fn parse_for_platform(input: &str, platform: TargetPlatform) -> Result<Self, MenuError> {
        if input
            .chars()
            .any(|ch| ch.is_control() || is_bidi_override(ch))
        {
            return Err(MenuError::InvalidAccelerator {
                input: input.to_string(),
                reason: "accelerator must not contain control or bidi override characters"
                    .to_string(),
            });
        }
        if input.len() > MAX_ACCELERATOR_BYTES {
            return Err(MenuError::InvalidAccelerator {
                input: input.to_string(),
                reason: format!(
                    "accelerator exceeds maximum length ({} > {MAX_ACCELERATOR_BYTES} bytes)",
                    input.len()
                ),
            });
        }

        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(MenuError::EmptyAccelerator);
        }

        match Shortcut::parse_for_platform(input, platform) {
            Ok(shortcut) => Ok(Self::from(shortcut)),
            Err(ShortcutParseError::EmptyShortcut) => Err(MenuError::EmptyAccelerator),
            Err(ShortcutParseError::InvalidShortcut { reason, .. }) => {
                if let Some((rewritten, insert_token)) = rewrite_insert_key_token(trimmed) {
                    return match Shortcut::parse_for_platform(&rewritten, platform) {
                        Ok(shortcut) => Ok(Self::new(
                            AcceleratorModifiers::from(shortcut.modifiers()),
                            AcceleratorKey::Insert,
                        )),
                        Err(ShortcutParseError::EmptyShortcut) => Err(MenuError::EmptyAccelerator),
                        Err(ShortcutParseError::InvalidShortcut { reason, .. }) => {
                            Err(MenuError::InvalidAccelerator {
                                input: input.to_string(),
                                reason: reason.replace("`Delete`", &format!("`{insert_token}`")),
                            })
                        }
                    };
                }
                Err(MenuError::InvalidAccelerator {
                    input: input.to_string(),
                    reason,
                })
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn to_muda_accelerator(self) -> muda::accelerator::Accelerator {
        use muda::accelerator::Modifiers;

        let mut mods = Modifiers::empty();
        if self.modifiers.contains(AcceleratorModifiers::CONTROL) {
            mods |= Modifiers::CONTROL;
        }
        if self.modifiers.contains(AcceleratorModifiers::SHIFT) {
            mods |= Modifiers::SHIFT;
        }
        if self.modifiers.contains(AcceleratorModifiers::ALT) {
            mods |= Modifiers::ALT;
        }
        if self.modifiers.contains(AcceleratorModifiers::META) {
            mods |= Modifiers::META;
        }
        muda::accelerator::Accelerator::new(mods, self.key.to_muda_code())
    }
}

impl From<ShortcutModifiers> for AcceleratorModifiers {
    fn from(mods: ShortcutModifiers) -> Self {
        let mut out = Self::NONE;
        if mods.contains(ShortcutModifiers::CONTROL) {
            out.insert(Self::CONTROL);
        }
        if mods.contains(ShortcutModifiers::SHIFT) {
            out.insert(Self::SHIFT);
        }
        if mods.contains(ShortcutModifiers::ALT) {
            out.insert(Self::ALT);
        }
        if mods.contains(ShortcutModifiers::META) {
            out.insert(Self::META);
        }
        out
    }
}

impl From<KeyCode> for AcceleratorKey {
    fn from(key: KeyCode) -> Self {
        Self::from_runtime_key(key)
    }
}

impl From<Shortcut> for Accelerator {
    fn from(shortcut: Shortcut) -> Self {
        Self::new(
            AcceleratorModifiers::from(shortcut.modifiers()),
            AcceleratorKey::from(shortcut.key()),
        )
    }
}

fn rewrite_insert_key_token(trimmed: &str) -> Option<(String, &str)> {
    let mut saw_insert: Option<&str> = None;
    let mut parts = Vec::new();
    for raw in trimmed.split('+') {
        let tok = raw.trim();
        if tok.eq_ignore_ascii_case("insert") || tok.eq_ignore_ascii_case("ins") {
            saw_insert.get_or_insert(tok);
            parts.push("Delete");
        } else {
            parts.push(raw);
        }
    }
    saw_insert.map(|orig| (parts.join("+"), orig))
}

impl FromStr for Accelerator {
    type Err = MenuError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl<'de> Deserialize<'de> for AcceleratorModifiers {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = u8::deserialize(deserializer)?;
        if raw & !Self::ALL_MASK != 0 {
            return Err(serde::de::Error::custom(format!(
                "unknown accelerator modifier bits: 0x{raw:02x}"
            )));
        }
        Ok(Self(raw))
    }
}

impl fmt::Display for Accelerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (flag, label) in [
            (AcceleratorModifiers::META, "Meta"),
            (AcceleratorModifiers::CONTROL, "Ctrl"),
            (AcceleratorModifiers::ALT, "Alt"),
            (AcceleratorModifiers::SHIFT, "Shift"),
        ] {
            if self.modifiers.contains(flag) {
                f.write_str(label)?;
                f.write_str("+")?;
            }
        }
        f.write_str(self.key.as_str())
    }
}
