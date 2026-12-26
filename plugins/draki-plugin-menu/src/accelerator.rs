use std::fmt;
use std::str::FromStr;

use draki_runtime::TargetPlatform;
use serde::{Deserialize, Deserializer, Serialize};

use crate::MenuError;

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

    fn parse_token(upper: &str) -> Option<Self> {
        match upper {
            "A" | "KEYA" => Some(Self::KeyA),
            "B" | "KEYB" => Some(Self::KeyB),
            "C" | "KEYC" => Some(Self::KeyC),
            "D" | "KEYD" => Some(Self::KeyD),
            "E" | "KEYE" => Some(Self::KeyE),
            "F" | "KEYF" => Some(Self::KeyF),
            "G" | "KEYG" => Some(Self::KeyG),
            "H" | "KEYH" => Some(Self::KeyH),
            "I" | "KEYI" => Some(Self::KeyI),
            "J" | "KEYJ" => Some(Self::KeyJ),
            "K" | "KEYK" => Some(Self::KeyK),
            "L" | "KEYL" => Some(Self::KeyL),
            "M" | "KEYM" => Some(Self::KeyM),
            "N" | "KEYN" => Some(Self::KeyN),
            "O" | "KEYO" => Some(Self::KeyO),
            "P" | "KEYP" => Some(Self::KeyP),
            "Q" | "KEYQ" => Some(Self::KeyQ),
            "R" | "KEYR" => Some(Self::KeyR),
            "S" | "KEYS" => Some(Self::KeyS),
            "T" | "KEYT" => Some(Self::KeyT),
            "U" | "KEYU" => Some(Self::KeyU),
            "V" | "KEYV" => Some(Self::KeyV),
            "W" | "KEYW" => Some(Self::KeyW),
            "X" | "KEYX" => Some(Self::KeyX),
            "Y" | "KEYY" => Some(Self::KeyY),
            "Z" | "KEYZ" => Some(Self::KeyZ),
            "0" | "DIGIT0" => Some(Self::Digit0),
            "1" | "DIGIT1" => Some(Self::Digit1),
            "2" | "DIGIT2" => Some(Self::Digit2),
            "3" | "DIGIT3" => Some(Self::Digit3),
            "4" | "DIGIT4" => Some(Self::Digit4),
            "5" | "DIGIT5" => Some(Self::Digit5),
            "6" | "DIGIT6" => Some(Self::Digit6),
            "7" | "DIGIT7" => Some(Self::Digit7),
            "8" | "DIGIT8" => Some(Self::Digit8),
            "9" | "DIGIT9" => Some(Self::Digit9),
            "F1" => Some(Self::F1),
            "F2" => Some(Self::F2),
            "F3" => Some(Self::F3),
            "F4" => Some(Self::F4),
            "F5" => Some(Self::F5),
            "F6" => Some(Self::F6),
            "F7" => Some(Self::F7),
            "F8" => Some(Self::F8),
            "F9" => Some(Self::F9),
            "F10" => Some(Self::F10),
            "F11" => Some(Self::F11),
            "F12" => Some(Self::F12),
            "SPACE" => Some(Self::Space),
            "ENTER" | "RETURN" => Some(Self::Enter),
            "ESCAPE" | "ESC" => Some(Self::Escape),
            "TAB" => Some(Self::Tab),
            "BACKSPACE" => Some(Self::Backspace),
            "DELETE" | "DEL" => Some(Self::Delete),
            "INSERT" | "INS" => Some(Self::Insert),
            "HOME" => Some(Self::Home),
            "END" => Some(Self::End),
            "PAGEUP" => Some(Self::PageUp),
            "PAGEDOWN" => Some(Self::PageDown),
            "ARROWUP" | "UP" => Some(Self::ArrowUp),
            "ARROWDOWN" | "DOWN" => Some(Self::ArrowDown),
            "ARROWLEFT" | "LEFT" => Some(Self::ArrowLeft),
            "ARROWRIGHT" | "RIGHT" => Some(Self::ArrowRight),
            "MINUS" | "-" => Some(Self::Minus),
            "EQUAL" | "=" => Some(Self::Equal),
            "COMMA" | "," => Some(Self::Comma),
            "PERIOD" | "." => Some(Self::Period),
            "SLASH" | "/" => Some(Self::Slash),
            "BACKSLASH" | "\\" => Some(Self::Backslash),
            "BRACKETLEFT" | "[" => Some(Self::BracketLeft),
            "BRACKETRIGHT" | "]" => Some(Self::BracketRight),
            "SEMICOLON" | ";" => Some(Self::Semicolon),
            "QUOTE" | "'" => Some(Self::Quote),
            "BACKQUOTE" | "`" => Some(Self::Backquote),
            _ => None,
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
    pub fn parse_for_platform(input: &str, platform: TargetPlatform) -> Result<Self, MenuError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(MenuError::EmptyAccelerator);
        }

        let mut modifiers = AcceleratorModifiers::NONE;
        let mut key: Option<AcceleratorKey> = None;

        for raw_token in trimmed.split('+') {
            let token = raw_token.trim();
            if token.is_empty() {
                return Err(MenuError::InvalidAccelerator {
                    input: input.to_string(),
                    reason: "contains an empty token between `+` separators".to_string(),
                });
            }

            let upper = token.to_ascii_uppercase();
            if let Some(modifier) = parse_modifier(&upper, platform) {
                if key.is_some() {
                    return Err(MenuError::InvalidAccelerator {
                        input: input.to_string(),
                        reason: format!("modifier `{token}` must appear before the main key"),
                    });
                }
                if modifiers.contains(modifier) {
                    return Err(MenuError::InvalidAccelerator {
                        input: input.to_string(),
                        reason: format!("duplicate modifier `{token}`"),
                    });
                }
                modifiers.insert(modifier);
                continue;
            }

            if let Some(parsed_key) = AcceleratorKey::parse_token(&upper) {
                if key.is_some() {
                    return Err(MenuError::InvalidAccelerator {
                        input: input.to_string(),
                        reason: format!("multiple main keys specified (`{token}`)"),
                    });
                }
                key = Some(parsed_key);
                continue;
            }

            return Err(MenuError::InvalidAccelerator {
                input: input.to_string(),
                reason: format!("unrecognized modifier or key `{token}`"),
            });
        }

        let main_key = key.ok_or_else(|| MenuError::InvalidAccelerator {
            input: input.to_string(),
            reason: "accelerator must include a non-modifier main key".to_string(),
        })?;

        Ok(Self {
            modifiers,
            key: main_key,
        })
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

fn parse_modifier(upper: &str, platform: TargetPlatform) -> Option<AcceleratorModifiers> {
    match upper {
        "CMD" | "COMMAND" | "SUPER" | "META" => Some(AcceleratorModifiers::META),
        "CTRL" | "CONTROL" => Some(AcceleratorModifiers::CONTROL),
        "ALT" | "OPTION" => Some(AcceleratorModifiers::ALT),
        "SHIFT" => Some(AcceleratorModifiers::SHIFT),
        "CMDORCTRL" | "COMMANDORCONTROL" | "CMDORCONTROL" | "COMMANDORCTRL" => match platform {
            TargetPlatform::Macos => Some(AcceleratorModifiers::META),
            TargetPlatform::Linux | TargetPlatform::Windows | TargetPlatform::Wasm => {
                Some(AcceleratorModifiers::CONTROL)
            }
        },
        _ => None,
    }
}
