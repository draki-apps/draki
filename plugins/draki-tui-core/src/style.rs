//! Declarative styling primitives mapping Draki IR tokens to Ratatui styles and layout hints.

use ratatui::layout::Alignment;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{BorderType, Borders};

/// Terminal color value supporting RGB, ANSI named colors, and reset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiColor {
    #[default]
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    White,
    Rgb(u8, u8, u8),
    Rgba(u8, u8, u8, u8),
    Indexed(u8),
}

impl TuiColor {
    #[inline]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::Rgb(r, g, b)
    }

    /// Creates a terminal color from RGBA components (`a <= 0.01` becomes `Reset`,
    /// `0.01 < a < 0.99` preserves translucency metadata for overlay backdrops).
    #[inline]
    pub fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        if a <= 0.01 {
            Self::Reset
        } else if a < 0.99 {
            Self::Rgba(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
        } else {
            Self::Rgb(r, g, b)
        }
    }

    #[inline]
    pub const fn is_translucent(self) -> bool {
        matches!(self, Self::Rgba(_, _, _, a) if a < 252)
    }

    #[inline]
    pub const fn to_ratatui(self) -> Color {
        match self {
            Self::Reset => Color::Reset,
            Self::Black => Color::Black,
            Self::Red => Color::Red,
            Self::Green => Color::Green,
            Self::Yellow => Color::Yellow,
            Self::Blue => Color::Blue,
            Self::Magenta => Color::Magenta,
            Self::Cyan => Color::Cyan,
            Self::Gray => Color::Gray,
            Self::DarkGray => Color::DarkGray,
            Self::White => Color::White,
            Self::Rgb(r, g, b) | Self::Rgba(r, g, b, _) => Color::Rgb(r, g, b),
            Self::Indexed(idx) => Color::Indexed(idx),
        }
    }
}

/// Convenience helper matching Draki engine color emitters.
#[inline]
pub const fn rgb_u8(r: u8, g: u8, b: u8) -> TuiColor {
    TuiColor::rgb(r, g, b)
}

/// Convenience helper matching Draki engine RGBA color emitters.
#[inline]
pub fn rgba_f32(r: u8, g: u8, b: u8, a: f32) -> TuiColor {
    TuiColor::rgba(r, g, b, a)
}

/// Border rendering style for TUI containers and boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiBorder {
    #[default]
    None,
    Plain,
    Rounded,
    Double,
    Thick,
}

impl TuiBorder {
    /// Converts to Ratatui's [`BorderType`] when borders are enabled.
    #[inline]
    pub const fn to_border_type(self) -> Option<BorderType> {
        match self {
            Self::None => None,
            Self::Plain => Some(BorderType::Plain),
            Self::Rounded => Some(BorderType::Rounded),
            Self::Double => Some(BorderType::Double),
            Self::Thick => Some(BorderType::Thick),
        }
    }

    /// Parses a string border style name (`"plain"`, `"rounded"`, `"double"`, `"thick"`, `"none"`).
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plain" | "solid" | "single" => Self::Plain,
            "rounded" | "round" => Self::Rounded,
            "double" => Self::Double,
            "thick" | "bold" | "heavy" => Self::Thick,
            _ => Self::None,
        }
    }
}

/// Bitmask of enabled border edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuiBorderSides {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

impl Default for TuiBorderSides {
    fn default() -> Self {
        Self::ALL
    }
}

impl TuiBorderSides {
    pub const ALL: Self = Self {
        top: true,
        right: true,
        bottom: true,
        left: true,
    };

    pub const NONE: Self = Self {
        top: false,
        right: false,
        bottom: false,
        left: false,
    };

    #[inline]
    pub const fn any(self) -> bool {
        self.top || self.right || self.bottom || self.left
    }

    #[inline]
    pub fn to_ratatui_borders(self) -> Borders {
        let mut out = Borders::NONE;
        if self.top {
            out |= Borders::TOP;
        }
        if self.right {
            out |= Borders::RIGHT;
        }
        if self.bottom {
            out |= Borders::BOTTOM;
        }
        if self.left {
            out |= Borders::LEFT;
        }
        out
    }
}

/// Horizontal or vertical alignment in terminal cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiAlign {
    #[default]
    Start,
    Center,
    End,
}

impl TuiAlign {
    #[inline]
    pub const fn to_ratatui(self) -> Alignment {
        match self {
            Self::Start => Alignment::Left,
            Self::Center => Alignment::Center,
            Self::End => Alignment::Right,
        }
    }
}

/// Sizing constraint in terminal cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiLength {
    Fill,
    Shrink,
    Fixed(u16),
    Portion(u16),
}

/// Inner padding in terminal character cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TuiPadding {
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub left: u16,
}

impl TuiPadding {
    pub const ZERO: Self = Self {
        top: 0,
        right: 0,
        bottom: 0,
        left: 0,
    };

    #[inline]
    pub const fn new(top: u16, right: u16, bottom: u16, left: u16) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    #[inline]
    pub const fn all(v: u16) -> Self {
        Self::new(v, v, v, v)
    }

    #[inline]
    pub const fn xy(horizontal: u16, vertical: u16) -> Self {
        Self::new(vertical, horizontal, vertical, horizontal)
    }
}

/// Complete visual and layout style attached to a [`crate::TuiNode`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TuiStyle {
    pub fg: Option<TuiColor>,
    pub bg: Option<TuiColor>,
    pub border: TuiBorder,
    pub border_sides: TuiBorderSides,
    pub border_color: Option<TuiColor>,
    pub title: Option<String>,
    pub padding: TuiPadding,
    pub width: Option<TuiLength>,
    pub height: Option<TuiLength>,
    pub max_width: Option<u16>,
    pub max_height: Option<u16>,
    pub spacing: u16,
    pub align_x: Option<TuiAlign>,
    pub align_y: Option<TuiAlign>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub dim: bool,
    pub reversed: bool,
}

impl TuiStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fg(mut self, color: TuiColor) -> Self {
        self.fg = Some(color);
        self
    }

    pub fn bg(mut self, color: TuiColor) -> Self {
        self.bg = Some(color);
        self
    }

    pub fn border(mut self, border: TuiBorder) -> Self {
        self.border = border;
        self
    }

    pub fn border_sides(mut self, sides: TuiBorderSides) -> Self {
        self.border_sides = sides;
        if self.border == TuiBorder::None && sides.any() {
            self.border = TuiBorder::Plain;
        }
        self
    }

    pub fn border_color(mut self, color: TuiColor) -> Self {
        self.border_color = Some(color);
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn padding(mut self, padding: TuiPadding) -> Self {
        self.padding = padding;
        self
    }

    pub fn width(mut self, width: TuiLength) -> Self {
        self.width = Some(width);
        self
    }

    pub fn height(mut self, height: TuiLength) -> Self {
        self.height = Some(height);
        self
    }

    pub fn max_width(mut self, max_width: u16) -> Self {
        self.max_width = Some(max_width);
        self
    }

    pub fn max_height(mut self, max_height: u16) -> Self {
        self.max_height = Some(max_height);
        self
    }

    pub fn spacing(mut self, spacing: u16) -> Self {
        self.spacing = spacing;
        self
    }

    pub fn align_x(mut self, align: TuiAlign) -> Self {
        self.align_x = Some(align);
        self
    }

    pub fn align_y(mut self, align: TuiAlign) -> Self {
        self.align_y = Some(align);
        self
    }

    pub fn bold(mut self, enabled: bool) -> Self {
        self.bold = enabled;
        self
    }

    pub fn italic(mut self, enabled: bool) -> Self {
        self.italic = enabled;
        self
    }

    pub fn underline(mut self, enabled: bool) -> Self {
        self.underline = enabled;
        self
    }

    pub fn strikethrough(mut self, enabled: bool) -> Self {
        self.strikethrough = enabled;
        self
    }

    pub fn dim(mut self, enabled: bool) -> Self {
        self.dim = enabled;
        self
    }

    pub fn reversed(mut self, enabled: bool) -> Self {
        self.reversed = enabled;
        self
    }

    /// Returns whether this style draws a visible border box around the node.
    #[inline]
    pub const fn has_border(&self) -> bool {
        !matches!(self.border, TuiBorder::None) && self.border_sides.any()
    }

    /// Converts foreground, background, and text modifiers into a `ratatui::style::Style`.
    pub fn to_ratatui_style(&self) -> Style {
        let mut style = Style::default();
        if let Some(fg) = self.fg {
            style = style.fg(fg.to_ratatui());
        }
        if let Some(bg) = self.bg {
            style = style.bg(bg.to_ratatui());
        }
        if self.bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        if self.italic {
            style = style.add_modifier(Modifier::ITALIC);
        }
        if self.underline {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        if self.strikethrough {
            style = style.add_modifier(Modifier::CROSSED_OUT);
        }
        if self.dim {
            style = style.add_modifier(Modifier::DIM);
        }
        if self.reversed {
            style = style.add_modifier(Modifier::REVERSED);
        }
        style
    }
}
