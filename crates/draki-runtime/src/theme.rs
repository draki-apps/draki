/// Resolved light/dark display theme, independent of any GUI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn is_light(self) -> bool {
        matches!(self, Self::Light)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn toggle(&mut self) {
        *self = match *self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        };
    }
}

/// User theme preference, including OS-following `System` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Read-only theme snapshot passed into views and layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeContext {
    pub mode: ThemeMode,
    pub preference: ThemePreference,
}

impl ThemeContext {
    pub fn is_dark(self) -> bool {
        self.mode.is_dark()
    }

    pub fn is_light(self) -> bool {
        self.mode.is_light()
    }

    pub fn is_system(self) -> bool {
        matches!(self.preference, ThemePreference::System)
    }

    pub fn as_str(self) -> &'static str {
        self.mode.as_str()
    }
}

/// Theme switching commands handled by the host application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMessage {
    Toggle,
    SetLight,
    SetDark,
    SetSystem,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_toggle_roundtrip_and_context_modes() {
        let mut mode = ThemeMode::default();
        assert_eq!(mode, ThemeMode::Dark);
        assert!(mode.is_dark());
        assert!(!mode.is_light());
        assert_eq!(mode.as_str(), "dark");

        mode.toggle();
        assert!(mode.is_light());
        assert_eq!(mode.as_str(), "light");

        mode.toggle();
        assert!(mode.is_dark());
        assert_eq!(mode.as_str(), "dark");

        let sys_ctx = ThemeContext {
            mode: ThemeMode::Light,
            preference: ThemePreference::default(),
        };
        assert!(sys_ctx.is_light());
        assert!(!sys_ctx.is_dark());
        assert!(sys_ctx.is_system());
        assert_eq!(sys_ctx.as_str(), "light");

        let explicit_ctx = ThemeContext {
            mode: ThemeMode::Dark,
            preference: ThemePreference::Dark,
        };
        assert!(explicit_ctx.is_dark());
        assert!(!explicit_ctx.is_system());
        assert_eq!(explicit_ctx.as_str(), "dark");
    }
}
