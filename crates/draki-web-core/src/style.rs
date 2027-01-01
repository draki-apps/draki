//! CSS-aligned style model for `draki-web-core` nodes.

use std::collections::BTreeMap;

/// RGBA color value serialized to CSS `rgb(...)` / `rgba(...)` or hex notation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl WebColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Creates a color from normalized `0.0..=1.0` floating-point channels.
    pub fn from_f32(r: f32, g: f32, b: f32, a: f32) -> Self {
        let to_u8 = |v: f32| {
            if v.is_finite() {
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                0
            }
        };
        let alpha = if a.is_finite() {
            a.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            r: to_u8(r),
            g: to_u8(g),
            b: to_u8(b),
            a: alpha,
        }
    }

    /// Formats this color as a valid CSS color token.
    pub fn to_css(&self) -> String {
        let alpha = if self.a.is_finite() {
            self.a.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if (alpha - 1.0).abs() < 0.001 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("rgba({}, {}, {}, {:.3})", self.r, self.g, self.b, alpha)
        }
    }
}

/// CSS length / sizing unit for layout dimensions.
#[derive(Debug, Clone, PartialEq)]
pub enum WebLength {
    Auto,
    Fill,
    Shrink,
    Px(f32),
    Percent(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Flex(f32),
}

impl WebLength {
    pub fn to_css(&self) -> String {
        match self {
            Self::Auto => "auto".to_string(),
            Self::Fill => "100%".to_string(),
            Self::Shrink => "fit-content".to_string(),
            Self::Px(v) => format_px(*v),
            Self::Percent(v) => format!("{}%", trim_float(*v)),
            Self::Rem(v) => format!("{}rem", trim_float(*v)),
            Self::Vw(v) => format!("{}vw", trim_float(*v)),
            Self::Vh(v) => format!("{}vh", trim_float(*v)),
            Self::Flex(v) => format!("{}fr", trim_float(*v)),
        }
    }
}

/// Four-sided CSS spacing box (padding or margin).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WebSpacing {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl WebSpacing {
    pub const fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    pub const fn xy(x: f32, y: f32) -> Self {
        Self {
            top: y,
            right: x,
            bottom: y,
            left: x,
        }
    }

    pub const fn trbl(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    pub fn to_css(&self) -> String {
        let norm = |v: f32| if v.is_finite() { v } else { 0.0 };
        let top = norm(self.top);
        let right = norm(self.right);
        let bottom = norm(self.bottom);
        let left = norm(self.left);

        if (top - right).abs() < f32::EPSILON
            && (right - bottom).abs() < f32::EPSILON
            && (bottom - left).abs() < f32::EPSILON
        {
            format_px(top)
        } else if (top - bottom).abs() < f32::EPSILON && (left - right).abs() < f32::EPSILON {
            format!("{} {}", format_px(top), format_px(right))
        } else {
            format!(
                "{} {} {} {}",
                format_px(top),
                format_px(right),
                format_px(bottom),
                format_px(left)
            )
        }
    }
}

/// CSS border declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct WebBorder {
    pub width: f32,
    pub color: WebColor,
    pub style: &'static str,
}

impl WebBorder {
    pub const fn solid(width: f32, color: WebColor) -> Self {
        Self {
            width,
            color,
            style: "solid",
        }
    }

    pub fn to_css(&self) -> String {
        format!("{} {} {}", format_px(self.width), self.style, self.color.to_css())
    }
}

/// CSS box-shadow declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct WebShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: WebColor,
}

impl WebShadow {
    pub fn to_css(&self) -> String {
        format!(
            "{} {} {} {} {}",
            format_px(self.offset_x),
            format_px(self.offset_y),
            format_px(self.blur),
            format_px(self.spread),
            self.color.to_css()
        )
    }
}

/// CSS flex/grid cross-axis alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebAlign {
    Start,
    Center,
    End,
    Stretch,
    Baseline,
}

impl WebAlign {
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Start => "flex-start",
            Self::Center => "center",
            Self::End => "flex-end",
            Self::Stretch => "stretch",
            Self::Baseline => "baseline",
        }
    }
}

/// CSS flex/grid main-axis distribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebJustify {
    Start,
    Center,
    End,
    Between,
    Around,
    Evenly,
}

impl WebJustify {
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Start => "flex-start",
            Self::Center => "center",
            Self::End => "flex-end",
            Self::Between => "space-between",
            Self::Around => "space-around",
            Self::Evenly => "space-evenly",
        }
    }
}

/// CSS overflow mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebOverflow {
    Visible,
    Hidden,
    Scroll,
    Auto,
}

impl WebOverflow {
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
            Self::Scroll => "scroll",
            Self::Auto => "auto",
        }
    }
}

/// CSS text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebTextAlign {
    Left,
    Center,
    Right,
    Justify,
}

impl WebTextAlign {
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::Justify => "justify",
        }
    }
}

/// Declarative CSS style object attached to a [`crate::WebNode`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WebStyle {
    pub display: Option<String>,
    pub flex_direction: Option<String>,
    pub flex_wrap: Option<String>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub grid_template_columns: Option<String>,
    pub gap: Option<f32>,
    pub row_gap: Option<f32>,
    pub column_gap: Option<f32>,
    pub align_items: Option<WebAlign>,
    pub justify_content: Option<WebJustify>,
    pub align_self: Option<WebAlign>,
    pub width: Option<WebLength>,
    pub height: Option<WebLength>,
    pub min_width: Option<WebLength>,
    pub min_height: Option<WebLength>,
    pub max_width: Option<WebLength>,
    pub max_height: Option<WebLength>,
    pub padding: Option<WebSpacing>,
    pub margin: Option<WebSpacing>,
    pub background: Option<WebColor>,
    pub background_css: Option<String>,
    pub color: Option<WebColor>,
    pub border: Option<WebBorder>,
    pub border_radius: Option<f32>,
    pub shadow: Option<WebShadow>,
    pub opacity: Option<f32>,
    pub font_size: Option<f32>,
    pub font_weight: Option<u16>,
    pub font_family: Option<String>,
    pub font_italic: Option<bool>,
    pub line_height: Option<f32>,
    pub letter_spacing: Option<f32>,
    pub text_align: Option<WebTextAlign>,
    pub text_decoration: Option<String>,
    pub overflow: Option<WebOverflow>,
    pub overflow_x: Option<WebOverflow>,
    pub overflow_y: Option<WebOverflow>,
    pub position: Option<String>,
    pub top: Option<WebLength>,
    pub right: Option<WebLength>,
    pub bottom: Option<WebLength>,
    pub left: Option<WebLength>,
    pub z_index: Option<i32>,
    pub cursor: Option<String>,
    pub transform: Option<String>,
    pub transition: Option<String>,
    pub backdrop_filter: Option<String>,
    pub user_select: Option<String>,
    pub hover: Option<Box<WebStyle>>,
    pub dark: Option<Box<WebStyle>>,
    pub custom: BTreeMap<String, String>,
}

impl WebStyle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn display(mut self, value: impl Into<String>) -> Self {
        self.display = Some(value.into());
        self
    }

    pub fn flex_direction(mut self, value: impl Into<String>) -> Self {
        self.flex_direction = Some(value.into());
        self
    }

    pub fn flex_wrap(mut self, value: impl Into<String>) -> Self {
        self.flex_wrap = Some(value.into());
        self
    }

    pub fn flex_grow(mut self, value: f32) -> Self {
        self.flex_grow = Some(value);
        self
    }

    pub fn flex_shrink(mut self, value: f32) -> Self {
        self.flex_shrink = Some(value);
        self
    }

    pub fn gap(mut self, px: f32) -> Self {
        self.gap = Some(px);
        self
    }

    pub fn grid_cols(mut self, columns: u16) -> Self {
        self.grid_template_columns = Some(format!("repeat({}, minmax(0, 1fr))", columns.max(1)));
        self
    }

    pub fn align_items(mut self, align: WebAlign) -> Self {
        self.align_items = Some(align);
        self
    }

    pub fn justify_content(mut self, justify: WebJustify) -> Self {
        self.justify_content = Some(justify);
        self
    }

    pub fn width(mut self, len: WebLength) -> Self {
        self.width = Some(len);
        self
    }

    pub fn height(mut self, len: WebLength) -> Self {
        self.height = Some(len);
        self
    }

    pub fn min_width(mut self, len: WebLength) -> Self {
        self.min_width = Some(len);
        self
    }

    pub fn min_height(mut self, len: WebLength) -> Self {
        self.min_height = Some(len);
        self
    }

    pub fn max_width(mut self, len: WebLength) -> Self {
        self.max_width = Some(len);
        self
    }

    pub fn max_height(mut self, len: WebLength) -> Self {
        self.max_height = Some(len);
        self
    }

    pub fn padding(mut self, spacing: WebSpacing) -> Self {
        self.padding = Some(spacing);
        self
    }

    pub fn margin(mut self, spacing: WebSpacing) -> Self {
        self.margin = Some(spacing);
        self
    }

    pub fn bg(mut self, color: WebColor) -> Self {
        self.background = Some(color);
        self
    }

    pub fn bg_css(mut self, css: impl Into<String>) -> Self {
        self.background_css = Some(css.into());
        self
    }

    pub fn text_color(mut self, color: WebColor) -> Self {
        self.color = Some(color);
        self
    }

    pub fn border(mut self, width: f32, color: WebColor) -> Self {
        self.border = Some(WebBorder::solid(width, color));
        self
    }

    pub fn radius(mut self, px: f32) -> Self {
        self.border_radius = Some(px);
        self
    }

    pub fn shadow(mut self, shadow: WebShadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    pub fn opacity(mut self, value: f32) -> Self {
        let clamped = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.opacity = Some(clamped);
        self
    }

    pub fn font_size(mut self, px: f32) -> Self {
        self.font_size = Some(px);
        self
    }

    pub fn font_weight(mut self, weight: u16) -> Self {
        self.font_weight = Some(weight);
        self
    }

    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    pub fn italic(mut self, enabled: bool) -> Self {
        self.font_italic = Some(enabled);
        self
    }

    pub fn line_height(mut self, value: f32) -> Self {
        self.line_height = Some(value);
        self
    }

    pub fn letter_spacing(mut self, px: f32) -> Self {
        self.letter_spacing = Some(px);
        self
    }

    pub fn text_align(mut self, align: WebTextAlign) -> Self {
        self.text_align = Some(align);
        self
    }

    pub fn text_decoration(mut self, decoration: impl Into<String>) -> Self {
        self.text_decoration = Some(decoration.into());
        self
    }

    pub fn overflow(mut self, overflow: WebOverflow) -> Self {
        self.overflow = Some(overflow);
        self
    }

    pub fn overflow_x(mut self, overflow: WebOverflow) -> Self {
        self.overflow_x = Some(overflow);
        self
    }

    pub fn overflow_y(mut self, overflow: WebOverflow) -> Self {
        self.overflow_y = Some(overflow);
        self
    }

    pub fn position(mut self, position: impl Into<String>) -> Self {
        self.position = Some(position.into());
        self
    }

    pub fn z_index(mut self, z: i32) -> Self {
        self.z_index = Some(z);
        self
    }

    pub fn cursor(mut self, cursor: impl Into<String>) -> Self {
        self.cursor = Some(cursor.into());
        self
    }

    pub fn transform(mut self, transform: impl Into<String>) -> Self {
        self.transform = Some(transform.into());
        self
    }

    fn append_transform(&mut self, part: String) {
        match &mut self.transform {
            Some(existing) if !existing.is_empty() => {
                existing.push(' ');
                existing.push_str(&part);
            }
            slot => *slot = Some(part),
        }
    }

    pub fn scale(mut self, factor: f32) -> Self {
        let f = if factor.is_finite() { factor } else { 1.0 };
        self.append_transform(format!("scale({})", trim_float(f)));
        self
    }

    pub fn scale_x(mut self, factor: f32) -> Self {
        let f = if factor.is_finite() { factor } else { 1.0 };
        self.append_transform(format!("scaleX({})", trim_float(f)));
        self
    }

    pub fn scale_y(mut self, factor: f32) -> Self {
        let f = if factor.is_finite() { factor } else { 1.0 };
        self.append_transform(format!("scaleY({})", trim_float(f)));
        self
    }

    pub fn scale_xy(mut self, x: f32, y: f32) -> Self {
        let sx = if x.is_finite() { x } else { 1.0 };
        let sy = if y.is_finite() { y } else { 1.0 };
        self.append_transform(format!("scale({}, {})", trim_float(sx), trim_float(sy)));
        self
    }

    pub fn rotate_deg(mut self, deg: f32) -> Self {
        let d = if deg.is_finite() { deg } else { 0.0 };
        self.append_transform(format!("rotate({}deg)", trim_float(d)));
        self
    }

    pub fn translate_x(mut self, px: f32) -> Self {
        self.append_transform(format!("translateX({})", format_px(px)));
        self
    }

    pub fn translate_y(mut self, px: f32) -> Self {
        self.append_transform(format!("translateY({})", format_px(px)));
        self
    }

    pub fn translate(mut self, x_px: f32, y_px: f32) -> Self {
        self.append_transform(format!("translate({}, {})", format_px(x_px), format_px(y_px)));
        self
    }

    pub fn hover_style(mut self, style: WebStyle) -> Self {
        match &mut self.hover {
            Some(existing) => existing.merge_from(&style),
            None => self.hover = Some(Box::new(style)),
        }
        self
    }

    pub fn dark_style(mut self, style: WebStyle) -> Self {
        match &mut self.dark {
            Some(existing) => existing.merge_from(&style),
            None => self.dark = Some(Box::new(style)),
        }
        self
    }

    pub fn transition(mut self, transition: impl Into<String>) -> Self {
        self.transition = Some(transition.into());
        self
    }

    pub fn backdrop_blur(mut self, px: f32) -> Self {
        self.backdrop_filter = Some(format!("blur({})", format_px(px)));
        self
    }

    pub fn custom_prop(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.custom.insert(name.into(), value.into());
        self
    }

    /// Merges `other` onto `self`, overriding only fields that are `Some` in `other`.
    pub fn merge_from(&mut self, other: &Self) {
        macro_rules! merge_opt {
            ($field:ident) => {
                if let Some(val) = &other.$field {
                    self.$field = Some(val.clone());
                }
            };
        }
        merge_opt!(display);
        merge_opt!(flex_direction);
        merge_opt!(flex_wrap);
        merge_opt!(flex_grow);
        merge_opt!(flex_shrink);
        merge_opt!(grid_template_columns);
        merge_opt!(gap);
        merge_opt!(row_gap);
        merge_opt!(column_gap);
        merge_opt!(align_items);
        merge_opt!(justify_content);
        merge_opt!(align_self);
        merge_opt!(width);
        merge_opt!(height);
        merge_opt!(min_width);
        merge_opt!(min_height);
        merge_opt!(max_width);
        merge_opt!(max_height);
        merge_opt!(padding);
        merge_opt!(margin);
        merge_opt!(background);
        merge_opt!(background_css);
        merge_opt!(color);
        merge_opt!(border);
        merge_opt!(border_radius);
        merge_opt!(shadow);
        merge_opt!(opacity);
        merge_opt!(font_size);
        merge_opt!(font_weight);
        merge_opt!(font_family);
        merge_opt!(font_italic);
        merge_opt!(line_height);
        merge_opt!(letter_spacing);
        merge_opt!(text_align);
        merge_opt!(text_decoration);
        merge_opt!(overflow);
        merge_opt!(overflow_x);
        merge_opt!(overflow_y);
        merge_opt!(position);
        merge_opt!(top);
        merge_opt!(right);
        merge_opt!(bottom);
        merge_opt!(left);
        merge_opt!(z_index);
        merge_opt!(cursor);
        merge_opt!(transform);
        merge_opt!(transition);
        merge_opt!(backdrop_filter);
        merge_opt!(user_select);
        if let Some(other_hover) = &other.hover {
            match &mut self.hover {
                Some(existing) => existing.merge_from(other_hover),
                None => self.hover = Some(other_hover.clone()),
            }
        }
        if let Some(other_dark) = &other.dark {
            match &mut self.dark {
                Some(existing) => existing.merge_from(other_dark),
                None => self.dark = Some(other_dark.clone()),
            }
        }
        for (k, v) in &other.custom {
            self.custom.insert(k.clone(), v.clone());
        }
    }

    /// Returns `true` when no CSS declarations or nested hover/dark overrides are present.
    pub fn is_empty(&self) -> bool {
        self.to_css_declarations().is_empty()
            && self.hover.as_deref().is_none_or(Self::is_empty)
            && self.dark.as_deref().is_none_or(Self::is_empty)
    }

    /// Serializes all populated fields into deterministic, sanitized CSS property declarations.
    pub fn to_css_declarations(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut push = |k: &str, v: String| {
            if crate::sanitize::is_valid_css_property_name(k)
                && crate::sanitize::is_safe_css_value(&v)
            {
                out.push((k.to_string(), v));
            }
        };

        if let Some(v) = &self.display {
            push("display", v.clone());
        }
        if let Some(v) = &self.flex_direction {
            push("flex-direction", v.clone());
        }
        if let Some(v) = &self.flex_wrap {
            push("flex-wrap", v.clone());
        }
        if let Some(v) = self.flex_grow {
            push("flex-grow", trim_float(v));
        }
        if let Some(v) = self.flex_shrink {
            push("flex-shrink", trim_float(v));
        }
        if let Some(v) = &self.grid_template_columns {
            push("grid-template-columns", v.clone());
        }
        if let Some(v) = self.gap {
            push("gap", format_px(v));
        }
        if let Some(v) = self.row_gap {
            push("row-gap", format_px(v));
        }
        if let Some(v) = self.column_gap {
            push("column-gap", format_px(v));
        }
        if let Some(v) = self.align_items {
            push("align-items", v.as_css().to_string());
        }
        if let Some(v) = self.justify_content {
            push("justify-content", v.as_css().to_string());
        }
        if let Some(v) = self.align_self {
            push("align-self", v.as_css().to_string());
        }
        if let Some(v) = &self.width {
            push("width", v.to_css());
        }
        if let Some(v) = &self.height {
            push("height", v.to_css());
        }
        if let Some(v) = &self.min_width {
            push("min-width", v.to_css());
        }
        if let Some(v) = &self.min_height {
            push("min-height", v.to_css());
        }
        if let Some(v) = &self.max_width {
            push("max-width", v.to_css());
        }
        if let Some(v) = &self.max_height {
            push("max-height", v.to_css());
        }
        if let Some(v) = &self.padding {
            push("padding", v.to_css());
        }
        if let Some(v) = &self.margin {
            push("margin", v.to_css());
        }
        if let Some(v) = &self.background_css {
            push("background", v.clone());
        } else if let Some(v) = &self.background {
            push("background-color", v.to_css());
        }
        if let Some(v) = &self.color {
            push("color", v.to_css());
        }
        if let Some(v) = &self.border {
            push("border", v.to_css());
        }
        if let Some(v) = self.border_radius {
            push("border-radius", format_px(v));
        }
        if let Some(v) = &self.shadow {
            push("box-shadow", v.to_css());
        }
        if let Some(v) = self.opacity {
            push("opacity", trim_float(v));
        }
        if let Some(v) = self.font_size {
            push("font-size", format_px(v));
        }
        if let Some(v) = self.font_weight {
            push("font-weight", v.to_string());
        }
        if let Some(v) = &self.font_family {
            push("font-family", v.clone());
        }
        if let Some(true) = self.font_italic {
            push("font-style", "italic".to_string());
        }
        if let Some(v) = self.line_height {
            push("line-height", trim_float(v));
        }
        if let Some(v) = self.letter_spacing {
            push("letter-spacing", format_px(v));
        }
        if let Some(v) = self.text_align {
            push("text-align", v.as_css().to_string());
        }
        if let Some(v) = &self.text_decoration {
            push("text-decoration", v.clone());
        }
        if let Some(v) = self.overflow {
            push("overflow", v.as_css().to_string());
        }
        if let Some(v) = self.overflow_x {
            push("overflow-x", v.as_css().to_string());
        }
        if let Some(v) = self.overflow_y {
            push("overflow-y", v.as_css().to_string());
        }
        if let Some(v) = &self.position {
            push("position", v.clone());
        }
        if let Some(v) = &self.top {
            push("top", v.to_css());
        }
        if let Some(v) = &self.right {
            push("right", v.to_css());
        }
        if let Some(v) = &self.bottom {
            push("bottom", v.to_css());
        }
        if let Some(v) = &self.left {
            push("left", v.to_css());
        }
        if let Some(v) = self.z_index {
            push("z-index", v.to_string());
        }
        if let Some(v) = &self.cursor {
            push("cursor", v.clone());
        }
        if let Some(v) = &self.transform {
            push("transform", v.clone());
        }
        if let Some(v) = &self.transition {
            push("transition", v.clone());
        }
        if let Some(v) = &self.backdrop_filter {
            push("backdrop-filter", v.clone());
        }
        if let Some(v) = &self.user_select {
            push("user-select", v.clone());
        }
        for (k, v) in &self.custom {
            push(k, v.clone());
        }
        out
    }

    /// Serializes into a single inline CSS string (`prop: val; prop2: val2`).
    pub fn to_inline_css(&self) -> String {
        self.to_css_declarations()
            .into_iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Serializes into `!important` CSS declarations for scoped `:hover`/`:active`/`:focus` and
    /// `[data-theme="dark"]` stylesheet rules so they override inline `style="..."` properties.
    pub(crate) fn to_important_inline_css(&self) -> String {
        self.to_css_declarations()
            .into_iter()
            .map(|(k, v)| format!("{k}: {}", ensure_important(&v)))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

fn ensure_important(value: &str) -> String {
    let trimmed = value.trim();
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    if compact.ends_with("!important") {
        trimmed.to_string()
    } else {
        format!("{trimmed} !important")
    }
}

fn format_px(v: f32) -> String {
    if !v.is_finite() || v.abs() < 0.0001 {
        "0".to_string()
    } else {
        format!("{}px", trim_float(v))
    }
}

pub(crate) fn trim_float(v: f32) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let s = format!("{v:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}
