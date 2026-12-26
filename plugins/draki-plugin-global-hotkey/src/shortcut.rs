use std::fmt;
use std::str::FromStr;

use draki_runtime::TargetPlatform;
use serde::{Deserialize, Serialize};

use crate::HotkeyError;

/// Bitmask of keyboard modifier keys for a global shortcut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShortcutModifiers(u8);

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

/// Supported non-modifier main keys for cross-platform global shortcuts.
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
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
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
            Self::ArrowUp => "ArrowUp",
            Self::ArrowDown => "ArrowDown",
            Self::ArrowLeft => "ArrowLeft",
            Self::ArrowRight => "ArrowRight",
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
            "ARROWUP" | "UP" => Some(Self::ArrowUp),
            "ARROWDOWN" | "DOWN" => Some(Self::ArrowDown),
            "ARROWLEFT" | "LEFT" => Some(Self::ArrowLeft),
            "ARROWRIGHT" | "RIGHT" => Some(Self::ArrowRight),
            _ => None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_native_code(self) -> global_hotkey::hotkey::Code {
        use global_hotkey::hotkey::Code;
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
            Self::ArrowUp => Code::ArrowUp,
            Self::ArrowDown => Code::ArrowDown,
            Self::ArrowLeft => Code::ArrowLeft,
            Self::ArrowRight => Code::ArrowRight,
        }
    }
}

/// Parsed cross-platform global keyboard shortcut.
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
    pub fn parse(input: &str) -> Result<Self, HotkeyError> {
        Self::parse_for_platform(input, TargetPlatform::current())
    }

    /// Parses a shortcut string resolving `CmdOrCtrl` for an explicit [`TargetPlatform`].
    pub fn parse_for_platform(input: &str, platform: TargetPlatform) -> Result<Self, HotkeyError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(HotkeyError::EmptyShortcut);
        }

        let mut modifiers = ShortcutModifiers::NONE;
        let mut key: Option<KeyCode> = None;

        for raw_token in trimmed.split('+') {
            let token = raw_token.trim();
            if token.is_empty() {
                return Err(HotkeyError::InvalidShortcut {
                    input: input.to_string(),
                    reason: "contains an empty token between `+` separators".to_string(),
                });
            }

            let upper = token.to_ascii_uppercase();
            if let Some(modifier) = parse_modifier(&upper, platform) {
                if key.is_some() {
                    return Err(HotkeyError::InvalidShortcut {
                        input: input.to_string(),
                        reason: format!("modifier `{token}` must appear before the main key"),
                    });
                }
                if modifiers.contains(modifier) {
                    return Err(HotkeyError::InvalidShortcut {
                        input: input.to_string(),
                        reason: format!("duplicate modifier `{token}`"),
                    });
                }
                modifiers.insert(modifier);
                continue;
            }

            if let Some(parsed_key) = KeyCode::parse_token(&upper) {
                if key.is_some() {
                    return Err(HotkeyError::InvalidShortcut {
                        input: input.to_string(),
                        reason: format!("multiple main keys specified (`{token}`)"),
                    });
                }
                key = Some(parsed_key);
                continue;
            }

            return Err(HotkeyError::InvalidShortcut {
                input: input.to_string(),
                reason: format!("unrecognized modifier or key `{token}`"),
            });
        }

        let main_key = key.ok_or_else(|| HotkeyError::InvalidShortcut {
            input: input.to_string(),
            reason: "shortcut must include a non-modifier main key".to_string(),
        })?;

        Ok(Self {
            modifiers,
            key: main_key,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_native_hotkey(self) -> global_hotkey::hotkey::HotKey {
        use global_hotkey::hotkey::{HotKey, Modifiers};

        let mut mods = Modifiers::empty();
        if self.modifiers.contains(ShortcutModifiers::CONTROL) {
            mods |= Modifiers::CONTROL;
        }
        if self.modifiers.contains(ShortcutModifiers::SHIFT) {
            mods |= Modifiers::SHIFT;
        }
        if self.modifiers.contains(ShortcutModifiers::ALT) {
            mods |= Modifiers::ALT;
        }
        if self.modifiers.contains(ShortcutModifiers::META) {
            mods |= Modifiers::META;
        }
        let opt_mods = if mods.is_empty() { None } else { Some(mods) };
        HotKey::new(opt_mods, self.key.to_native_code())
    }
}

impl FromStr for Shortcut {
    type Err = HotkeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&'static str> = Vec::with_capacity(5);
        if self.modifiers.contains(ShortcutModifiers::META) {
            parts.push("Meta");
        }
        if self.modifiers.contains(ShortcutModifiers::CONTROL) {
            parts.push("Ctrl");
        }
        if self.modifiers.contains(ShortcutModifiers::ALT) {
            parts.push("Alt");
        }
        if self.modifiers.contains(ShortcutModifiers::SHIFT) {
            parts.push("Shift");
        }
        parts.push(self.key.as_str());
        f.write_str(&parts.join("+"))
    }
}

fn parse_modifier(upper: &str, platform: TargetPlatform) -> Option<ShortcutModifiers> {
    match upper {
        "CMD" | "COMMAND" | "SUPER" | "META" => Some(ShortcutModifiers::META),
        "CTRL" | "CONTROL" => Some(ShortcutModifiers::CONTROL),
        "ALT" | "OPTION" => Some(ShortcutModifiers::ALT),
        "SHIFT" => Some(ShortcutModifiers::SHIFT),
        "CMDORCTRL" | "COMMANDORCONTROL" | "CMDORCONTROL" | "COMMANDORCTRL" => match platform {
            TargetPlatform::Macos => Some(ShortcutModifiers::META),
            TargetPlatform::Linux | TargetPlatform::Windows | TargetPlatform::Wasm => {
                Some(ShortcutModifiers::CONTROL)
            }
        },
        _ => None,
    }
}
