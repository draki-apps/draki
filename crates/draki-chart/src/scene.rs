//! Engine-agnostic 2D Display List (`ChartScene` / `DrawCommand`) and theme palette.

use crate::spec::{ChartClickEvent, ChartColor};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn contains(self, pt: Point) -> bool {
        self.width >= 0.0
            && self.height >= 0.0
            && pt.x >= self.x
            && pt.x <= self.x + self.width
            && pt.y >= self.y
            && pt.y <= self.y + self.height
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    MoveTo(Point),
    LineTo(Point),
    CubicTo { c1: Point, c2: Point, to: Point },
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle {
    pub color: ChartColor,
    pub width: f32,
    pub dash: Option<[f32; 2]>,
    pub round_cap: bool,
    pub round_join: bool,
}

impl StrokeStyle {
    #[inline]
    pub const fn solid(color: ChartColor, width: f32) -> Self {
        Self {
            color,
            width,
            dash: None,
            round_cap: true,
            round_join: true,
        }
    }

    #[inline]
    pub const fn dashed(color: ChartColor, width: f32, dash_len: f32, gap_len: f32) -> Self {
        Self {
            color,
            width,
            dash: Some([dash_len, gap_len]),
            round_cap: false,
            round_join: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlignH {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlignV {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextCmd {
    pub content: String,
    pub position: Point,
    pub color: ChartColor,
    pub size: f32,
    pub align_x: TextAlignH,
    pub align_y: TextAlignV,
    pub bold: bool,
}

/// Engine-agnostic vector drawing command emitted by [`crate::render_chart_scene`].
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    FillPath {
        commands: Vec<PathCmd>,
        color: ChartColor,
    },
    StrokePath {
        commands: Vec<PathCmd>,
        stroke: StrokeStyle,
    },
    FillRect {
        rect: Rect,
        color: ChartColor,
        radius: f32,
    },
    StrokeRect {
        rect: Rect,
        stroke: StrokeStyle,
        radius: f32,
    },
    FillCircle {
        center: Point,
        radius: f32,
        color: ChartColor,
    },
    StrokeCircle {
        center: Point,
        radius: f32,
        stroke: StrokeStyle,
    },
    Line {
        from: Point,
        to: Point,
        stroke: StrokeStyle,
    },
    Text(TextCmd),
    PushClip(Rect),
    PopClip,
}

/// Interactive hit-target for a clickable legend entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegendHitItem {
    pub series_index: usize,
    pub rect: Rect,
}

/// Complete rendered frame output produced by [`crate::render_chart_scene`].
#[derive(Debug, Clone, Default)]
pub struct ChartScene {
    pub size: Size,
    pub commands: Vec<DrawCommand>,
    pub legend_hits: Vec<LegendHitItem>,
    pub hovered_click: Option<ChartClickEvent>,
    pub reset_zoom_rect: Option<Rect>,
    pub plot_rect: Option<Rect>,
}

impl ChartScene {
    pub fn new(size: Size) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }

    #[inline]
    pub fn push(&mut self, cmd: DrawCommand) {
        self.commands.push(cmd);
    }
}

/// Neutral surface, chrome, grid, and typography palette derived from light/dark mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartThemePalette {
    pub text: ChartColor,
    pub muted: ChartColor,
    pub grid: ChartColor,
    pub zero_line: ChartColor,
    pub crosshair: ChartColor,
    pub tooltip_bg: ChartColor,
    pub tooltip_border: ChartColor,
    pub point_ring_bg: ChartColor,
    pub track_bg: ChartColor,
    pub pill_bg: ChartColor,
    pub pill_border: ChartColor,
}

impl ChartThemePalette {
    pub fn resolve(is_dark: bool) -> Self {
        if is_dark {
            Self {
                text: ChartColor::from_rgb8(244, 244, 245),
                muted: ChartColor::from_rgb8(161, 161, 170),
                grid: ChartColor::from_rgba8(255, 255, 255, 0.08),
                zero_line: ChartColor::from_rgba8(255, 255, 255, 0.24),
                crosshair: ChartColor::from_rgba8(161, 161, 170, 0.42),
                tooltip_bg: ChartColor::from_rgba8(24, 24, 27, 0.96),
                tooltip_border: ChartColor::from_rgb8(63, 63, 70),
                point_ring_bg: ChartColor::from_rgb8(24, 24, 27),
                track_bg: ChartColor::from_rgba8(255, 255, 255, 0.09),
                pill_bg: ChartColor::from_rgba8(39, 39, 42, 0.92),
                pill_border: ChartColor::from_rgb8(82, 82, 91),
            }
        } else {
            Self {
                text: ChartColor::from_rgb8(24, 24, 27),
                muted: ChartColor::from_rgb8(113, 113, 122),
                grid: ChartColor::from_rgba8(24, 24, 27, 0.08),
                zero_line: ChartColor::from_rgba8(24, 24, 27, 0.22),
                crosshair: ChartColor::from_rgba8(113, 113, 122, 0.42),
                tooltip_bg: ChartColor::from_rgba8(255, 255, 255, 0.97),
                tooltip_border: ChartColor::from_rgb8(228, 228, 231),
                point_ring_bg: ChartColor::WHITE,
                track_bg: ChartColor::from_rgba8(24, 24, 27, 0.08),
                pill_bg: ChartColor::from_rgba8(244, 244, 245, 0.95),
                pill_border: ChartColor::from_rgb8(212, 212, 216),
            }
        }
    }
}

/// Estimates display width in logical pixels accounting for narrow Latin and wide CJK glyphs.
pub fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    if !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    let mut units = 0.0_f32;
    for ch in text.chars() {
        units += if is_wide_char(ch) {
            1.02
        } else if matches!(
            ch,
            'i' | 'l' | 'I' | '.' | ',' | ':' | ';' | '!' | '|' | ' '
        ) {
            0.34
        } else if matches!(ch, 'm' | 'w' | 'M' | 'W') {
            0.78
        } else {
            0.58
        };
    }
    units * font_size
}

#[inline]
fn is_wide_char(ch: char) -> bool {
    let c = ch as u32;
    c >= 0x1100
        && ((0x1100..=0x115F).contains(&c)
            || (0x2E80..=0xA4CF).contains(&c)
            || (0xAC00..=0xD7A3).contains(&c)
            || (0xF900..=0xFAFF).contains(&c)
            || (0xFE10..=0xFE6F).contains(&c)
            || (0xFF00..=0xFF60).contains(&c)
            || (0x20000..=0x2FFFD).contains(&c))
}
