//! Declarative TUI widget tree (`TuiNode<M>`) and composable node builders.

use std::fmt;
use std::sync::Arc;

use crate::style::{
    TuiAlign, TuiBorder, TuiBorderSides, TuiColor, TuiLength, TuiPadding, TuiStyle,
};

/// Callback transforming a typed control value into an application message `M`.
pub type ValueCallback<T, M> = Arc<dyn Fn(T) -> M>;

/// Headless-testable plain text buffer backing `<TextEditor>` state in TUI apps.
#[derive(Debug, derive_more::Display, Clone, Default, PartialEq, Eq)]
#[display("{text}")]
pub struct TextBuffer {
    text: String,
}

impl TextBuffer {
    pub fn with_text(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    #[inline]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[inline]
    pub fn set_text(&mut self, next: impl Into<String>) {
        self.text = next.into();
    }
}

impl AsRef<str> for TextBuffer {
    #[inline]
    fn as_ref(&self) -> &str {
        &self.text
    }
}

/// Inline styled text span used inside [`TuiNode::RichText`].
#[derive(Clone)]
pub struct TuiSpan<M> {
    pub text: String,
    pub style: TuiStyle,
    pub on_press: Option<M>,
}

impl<M> TuiSpan<M> {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: TuiStyle::default(),
            on_press: None,
        }
    }

    pub fn style(mut self, style: TuiStyle) -> Self {
        self.style = style;
        self
    }

    pub fn fg(mut self, color: TuiColor) -> Self {
        self.style.fg = Some(color);
        self
    }

    pub fn bg(mut self, color: TuiColor) -> Self {
        self.style.bg = Some(color);
        self
    }

    pub fn bold(mut self, enabled: bool) -> Self {
        self.style.bold = enabled;
        self
    }

    pub fn italic(mut self, enabled: bool) -> Self {
        self.style.italic = enabled;
        self
    }

    pub fn underline(mut self, enabled: bool) -> Self {
        self.style.underline = enabled;
        self
    }

    pub fn strikethrough(mut self, enabled: bool) -> Self {
        self.style.strikethrough = enabled;
        self
    }

    pub fn on_press(mut self, msg: M) -> Self {
        self.on_press = Some(msg);
        self
    }
}

impl<M> fmt::Debug for TuiSpan<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TuiSpan")
            .field("text", &self.text)
            .field("style", &self.style)
            .field("clickable", &self.on_press.is_some())
            .finish()
    }
}

/// Terminal visualization mode for `<Chart>` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TuiChartKind {
    #[default]
    Sparkline,
    Bar,
}

/// Declarative TUI widget tree node rendered onto a Ratatui frame.
pub enum TuiNode<M> {
    Empty,
    Container {
        child: Box<TuiNode<M>>,
        style: TuiStyle,
    },
    Column {
        children: Vec<TuiNode<M>>,
        style: TuiStyle,
    },
    Row {
        children: Vec<TuiNode<M>>,
        style: TuiStyle,
    },
    Stack {
        layers: Vec<TuiNode<M>>,
        style: TuiStyle,
    },
    ScrollArea {
        id: String,
        children: Vec<TuiNode<M>>,
        style: TuiStyle,
    },
    Divider {
        vertical: bool,
        style: TuiStyle,
    },
    Spacer {
        style: TuiStyle,
    },
    Grid {
        columns: u16,
        children: Vec<TuiNode<M>>,
        style: TuiStyle,
    },
    Text {
        content: String,
        style: TuiStyle,
    },
    RichText {
        spans: Vec<TuiSpan<M>>,
        style: TuiStyle,
    },
    Button {
        label: Option<String>,
        child: Option<Box<TuiNode<M>>>,
        on_press: Option<M>,
        disabled: bool,
        style: TuiStyle,
    },
    Input {
        id: String,
        value: String,
        placeholder: String,
        masked: bool,
        disabled: bool,
        on_change: Option<ValueCallback<String, M>>,
        on_submit: Option<M>,
        style: TuiStyle,
    },
    Checkbox {
        label: String,
        checked: bool,
        disabled: bool,
        on_toggle: Option<ValueCallback<bool, M>>,
        style: TuiStyle,
    },
    Switch {
        label: String,
        checked: bool,
        disabled: bool,
        on_toggle: Option<ValueCallback<bool, M>>,
        style: TuiStyle,
    },
    Slider {
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        on_change: Option<ValueCallback<f32, M>>,
        style: TuiStyle,
    },
    Progress {
        value: f32,
        min: f32,
        max: f32,
        label: Option<String>,
        style: TuiStyle,
    },
    Select {
        options: Vec<String>,
        selected: Option<String>,
        placeholder: String,
        on_select: Option<ValueCallback<String, M>>,
        style: TuiStyle,
    },
    Radio {
        label: String,
        value: String,
        selected: bool,
        on_select: Option<ValueCallback<String, M>>,
        style: TuiStyle,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
        style: TuiStyle,
    },
    Markdown {
        source: String,
        style: TuiStyle,
    },
    TextEditor {
        id: String,
        value: String,
        placeholder: String,
        on_change: Option<ValueCallback<String, M>>,
        style: TuiStyle,
    },
    Tooltip {
        child: Box<TuiNode<M>>,
        tip: String,
        style: TuiStyle,
    },
    Chart {
        title: Option<String>,
        kind: TuiChartKind,
        labels: Vec<String>,
        values: Vec<u64>,
        style: TuiStyle,
    },
    MouseArea {
        child: Box<TuiNode<M>>,
        on_press: Option<M>,
        on_right_press: Option<M>,
        style: TuiStyle,
    },
    Opaque {
        child: Box<TuiNode<M>>,
    },
    TuiBox {
        title: Option<String>,
        border: TuiBorder,
        child: Box<TuiNode<M>>,
        style: TuiStyle,
    },
    TuiList {
        items: Vec<String>,
        selected: Option<usize>,
        selected_value: Option<String>,
        title: Option<String>,
        highlight_symbol: String,
        on_select: Option<ValueCallback<String, M>>,
        on_select_index: Option<ValueCallback<usize, M>>,
        style: TuiStyle,
    },
    TuiGauge {
        ratio: f64,
        label: Option<String>,
        title: Option<String>,
        style: TuiStyle,
    },
    TuiStatusBar {
        left: String,
        center: String,
        right: String,
        style: TuiStyle,
    },
    TuiSparkline {
        title: Option<String>,
        data: Vec<u64>,
        max: Option<u64>,
        style: TuiStyle,
    },
}

impl<M> TuiNode<M> {
    /// Returns `true` if this node renders nothing (used to skip closed overlay layers).
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Opaque { child } => child.is_empty(),
            _ => false,
        }
    }

    /// Extracts concise plain text from a node tree (useful for table cells and compact labels).
    pub fn plain_text(&self) -> String {
        match self {
            Self::Empty | Self::Spacer { .. } | Self::Divider { .. } => String::new(),
            Self::Text { content, .. } => content.clone(),
            Self::RichText { spans, .. } => spans.iter().map(|s| s.text.as_str()).collect(),
            Self::Button { label, child, .. } => label
                .clone()
                .or_else(|| child.as_deref().map(Self::plain_text))
                .unwrap_or_default(),
            Self::Input {
                value,
                placeholder,
                masked,
                ..
            } => {
                if value.is_empty() {
                    placeholder.clone()
                } else if *masked {
                    "•".repeat(value.chars().count())
                } else {
                    value.clone()
                }
            }
            Self::Checkbox { label, checked, .. } => {
                format!("{} {label}", if *checked { "[x]" } else { "[ ]" })
            }
            Self::Switch { label, checked, .. } => {
                format!("{} {label}", if *checked { "[ON]" } else { "[OFF]" })
            }
            Self::Radio {
                label, selected, ..
            } => format!("{} {label}", if *selected { "(•)" } else { "( )" }),
            Self::Select {
                selected,
                placeholder,
                ..
            } => selected.clone().unwrap_or_else(|| placeholder.clone()),
            Self::Slider { value, .. } => {
                let safe = if value.is_finite() { *value } else { 0.0 };
                format!("{safe:.0}")
            }
            Self::Progress {
                value, min, max, ..
            } => {
                let pct = normalized_ratio(*value, *min, *max) * 100.0;
                format!("{pct:.0}%")
            }
            Self::Markdown { source, .. } => source.clone(),
            Self::TextEditor { value, .. } => value.clone(),
            Self::Container { child, .. }
            | Self::Tooltip { child, .. }
            | Self::MouseArea { child, .. }
            | Self::Opaque { child }
            | Self::TuiBox { child, .. } => child.plain_text(),
            Self::Column { children, .. }
            | Self::Row { children, .. }
            | Self::ScrollArea { children, .. }
            | Self::Grid { children, .. } => children
                .iter()
                .map(Self::plain_text)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            Self::Stack { layers, .. } => layers.first().map(Self::plain_text).unwrap_or_default(),
            Self::Table { headers, .. } => headers.join(" | "),
            Self::Chart { title, .. } | Self::TuiSparkline { title, .. } => {
                title.clone().unwrap_or_default()
            }
            Self::TuiList { items, .. } => items.join(", "),
            Self::TuiGauge { ratio, label, .. } => label.clone().unwrap_or_else(|| {
                let safe_ratio = if ratio.is_finite() {
                    ratio.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                format!("{:.0}%", safe_ratio * 100.0)
            }),
            Self::TuiStatusBar {
                left,
                center,
                right,
                ..
            } => [left.as_str(), center.as_str(), right.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" | "),
        }
    }

    /// Returns a reference to the node's [`TuiStyle`], if present (forwarding through `Opaque`).
    pub fn style(&self) -> Option<&TuiStyle> {
        match self {
            Self::Empty => None,
            Self::Opaque { child } => child.style(),
            Self::Container { style, .. }
            | Self::Column { style, .. }
            | Self::Row { style, .. }
            | Self::Stack { style, .. }
            | Self::ScrollArea { style, .. }
            | Self::Divider { style, .. }
            | Self::Spacer { style }
            | Self::Grid { style, .. }
            | Self::Text { style, .. }
            | Self::RichText { style, .. }
            | Self::Button { style, .. }
            | Self::Input { style, .. }
            | Self::Checkbox { style, .. }
            | Self::Switch { style, .. }
            | Self::Slider { style, .. }
            | Self::Progress { style, .. }
            | Self::Select { style, .. }
            | Self::Radio { style, .. }
            | Self::Table { style, .. }
            | Self::Markdown { style, .. }
            | Self::TextEditor { style, .. }
            | Self::Tooltip { style, .. }
            | Self::Chart { style, .. }
            | Self::MouseArea { style, .. }
            | Self::TuiBox { style, .. }
            | Self::TuiList { style, .. }
            | Self::TuiGauge { style, .. }
            | Self::TuiStatusBar { style, .. }
            | Self::TuiSparkline { style, .. } => Some(style),
        }
    }

    /// Returns a mutable reference to the node's [`TuiStyle`], if present.
    pub fn style_mut(&mut self) -> Option<&mut TuiStyle> {
        match self {
            Self::Empty | Self::Opaque { .. } => None,
            Self::Container { style, .. }
            | Self::Column { style, .. }
            | Self::Row { style, .. }
            | Self::Stack { style, .. }
            | Self::ScrollArea { style, .. }
            | Self::Divider { style, .. }
            | Self::Spacer { style }
            | Self::Grid { style, .. }
            | Self::Text { style, .. }
            | Self::RichText { style, .. }
            | Self::Button { style, .. }
            | Self::Input { style, .. }
            | Self::Checkbox { style, .. }
            | Self::Switch { style, .. }
            | Self::Slider { style, .. }
            | Self::Progress { style, .. }
            | Self::Select { style, .. }
            | Self::Radio { style, .. }
            | Self::Table { style, .. }
            | Self::Markdown { style, .. }
            | Self::TextEditor { style, .. }
            | Self::Tooltip { style, .. }
            | Self::Chart { style, .. }
            | Self::MouseArea { style, .. }
            | Self::TuiBox { style, .. }
            | Self::TuiList { style, .. }
            | Self::TuiGauge { style, .. }
            | Self::TuiStatusBar { style, .. }
            | Self::TuiSparkline { style, .. } => Some(style),
        }
    }

    pub fn with_style(mut self, next: TuiStyle) -> Self {
        if let Some(s) = self.style_mut() {
            *s = next;
        }
        self
    }

    pub fn fg(mut self, color: TuiColor) -> Self {
        if let Some(s) = self.style_mut() {
            s.fg = Some(color);
        }
        self
    }

    pub fn bg(mut self, color: TuiColor) -> Self {
        if let Some(s) = self.style_mut() {
            s.bg = Some(color);
        }
        self
    }

    pub fn border(mut self, border: TuiBorder) -> Self {
        if let Self::TuiBox {
            border: box_border, ..
        } = &mut self
        {
            *box_border = border;
        }
        if let Some(s) = self.style_mut() {
            s.border = border;
        }
        self
    }

    pub fn border_sides(mut self, sides: TuiBorderSides) -> Self {
        if let Some(s) = self.style_mut() {
            s.border_sides = sides;
            if s.border == TuiBorder::None && sides.any() {
                s.border = TuiBorder::Plain;
            }
        }
        self
    }

    pub fn border_color(mut self, color: TuiColor) -> Self {
        if let Some(s) = self.style_mut() {
            s.border_color = Some(color);
        }
        self
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        let title_str = title.into();
        match &mut self {
            Self::TuiBox { title: t, .. }
            | Self::TuiList { title: t, .. }
            | Self::TuiGauge { title: t, .. }
            | Self::TuiSparkline { title: t, .. }
            | Self::Chart { title: t, .. } => {
                *t = Some(title_str.clone());
            }
            _ => {}
        }
        if let Some(s) = self.style_mut() {
            s.title = Some(title_str);
        }
        self
    }

    pub fn padding(mut self, padding: TuiPadding) -> Self {
        if let Some(s) = self.style_mut() {
            s.padding = padding;
        }
        self
    }

    pub fn width(mut self, width: TuiLength) -> Self {
        if let Some(s) = self.style_mut() {
            s.width = Some(width);
        }
        self
    }

    pub fn height(mut self, height: TuiLength) -> Self {
        if let Some(s) = self.style_mut() {
            s.height = Some(height);
        }
        self
    }

    pub fn max_width(mut self, max_width: u16) -> Self {
        if let Some(s) = self.style_mut() {
            s.max_width = Some(max_width);
        }
        self
    }

    pub fn max_height(mut self, max_height: u16) -> Self {
        if let Some(s) = self.style_mut() {
            s.max_height = Some(max_height);
        }
        self
    }

    pub fn spacing(mut self, spacing: u16) -> Self {
        if let Some(s) = self.style_mut() {
            s.spacing = spacing;
        }
        self
    }

    pub fn align_x(mut self, align: TuiAlign) -> Self {
        if let Some(s) = self.style_mut() {
            s.align_x = Some(align);
        }
        self
    }

    pub fn align_y(mut self, align: TuiAlign) -> Self {
        if let Some(s) = self.style_mut() {
            s.align_y = Some(align);
        }
        self
    }

    pub fn bold(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.bold = enabled;
        }
        self
    }

    pub fn italic(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.italic = enabled;
        }
        self
    }

    pub fn underline(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.underline = enabled;
        }
        self
    }

    pub fn strikethrough(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.strikethrough = enabled;
        }
        self
    }

    pub fn dim(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.dim = enabled;
        }
        self
    }

    pub fn reversed(mut self, enabled: bool) -> Self {
        if let Some(s) = self.style_mut() {
            s.reversed = enabled;
        }
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        match &mut self {
            Self::Button { disabled, .. }
            | Self::Input { disabled, .. }
            | Self::Checkbox { disabled, .. }
            | Self::Switch { disabled, .. } => {
                *disabled = is_disabled;
            }
            _ => {}
        }
        self
    }

    pub fn masked(mut self, is_masked: bool) -> Self {
        if let Self::Input { masked, .. } = &mut self {
            *masked = is_masked;
        }
        self
    }

    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        match &mut self {
            Self::Input { placeholder, .. }
            | Self::Select { placeholder, .. }
            | Self::TextEditor { placeholder, .. } => {
                *placeholder = text.into();
            }
            _ => {}
        }
        self
    }

    pub fn highlight_symbol(mut self, symbol: impl Into<String>) -> Self {
        if let Self::TuiList {
            highlight_symbol, ..
        } = &mut self
        {
            *highlight_symbol = symbol.into();
        }
        self
    }

    pub fn selected_value(mut self, val: impl Into<String>) -> Self {
        if let Self::TuiList { selected_value, .. } = &mut self {
            *selected_value = Some(val.into());
        }
        self
    }

    pub fn on_select_index(mut self, cb: impl Fn(usize) -> M + 'static) -> Self {
        if let Self::TuiList {
            on_select_index, ..
        } = &mut self
        {
            *on_select_index = Some(Arc::new(cb));
        }
        self
    }

    pub fn max_value(mut self, max: u64) -> Self {
        if let Self::TuiSparkline { max: m, .. } = &mut self {
            *m = Some(max);
        }
        self
    }

    pub fn on_right_press(mut self, msg: M) -> Self {
        if let Self::MouseArea { on_right_press, .. } = &mut self {
            *on_right_press = Some(msg);
        }
        self
    }
}

/// Normalizes `value` within `[min, max]` into `[0.0, 1.0]`.
/// Returns `0.0` when any input is non-finite or `max - min <= f64::EPSILON`.
#[inline]
pub fn normalized_ratio(value: f32, min: f32, max: f32) -> f64 {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() {
        return 0.0;
    }
    let span = f64::from(max) - f64::from(min);
    if !span.is_finite() || span <= f64::EPSILON {
        return 0.0;
    }
    let ratio = (f64::from(value) - f64::from(min)) / span;
    if !ratio.is_finite() {
        return 0.0;
    }
    ratio.clamp(0.0, 1.0)
}

/// Sanitizes slider `(value, min, max, step)` so `lo <= hi`, all components are finite,
/// `value` is clamped into `[lo, hi]`, and `step > 0.0`.
#[inline]
pub(crate) fn sanitize_slider_params(
    value: f32,
    min: f32,
    max: f32,
    step: f32,
) -> (f32, f32, f32, f32) {
    let raw_min = if min.is_finite() { min } else { 0.0 };
    let raw_max = if max.is_finite() { max } else { raw_min };
    let (lo, hi) = if raw_min <= raw_max {
        (raw_min, raw_max)
    } else {
        (raw_max, raw_min)
    };
    let safe_value = if value.is_finite() {
        value.clamp(lo, hi)
    } else {
        lo
    };
    let safe_step = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    (safe_value, lo, hi, safe_step)
}

pub fn empty<M>() -> TuiNode<M> {
    TuiNode::Empty
}

pub fn container<M>(child: TuiNode<M>) -> TuiNode<M> {
    TuiNode::Container {
        child: Box::new(child),
        style: TuiStyle::default(),
    }
}

pub fn column<M>(children: Vec<TuiNode<M>>) -> TuiNode<M> {
    TuiNode::Column {
        children,
        style: TuiStyle::default(),
    }
}

pub fn row<M>(children: Vec<TuiNode<M>>) -> TuiNode<M> {
    TuiNode::Row {
        children,
        style: TuiStyle::default(),
    }
}

pub fn stack<M>(layers: Vec<TuiNode<M>>) -> TuiNode<M> {
    TuiNode::Stack {
        layers,
        style: TuiStyle::default(),
    }
}

pub fn scroll_area<M>(id: impl Into<String>, children: Vec<TuiNode<M>>) -> TuiNode<M> {
    TuiNode::ScrollArea {
        id: id.into(),
        children,
        style: TuiStyle::default(),
    }
}

pub fn divider<M>(vertical: bool) -> TuiNode<M> {
    TuiNode::Divider {
        vertical,
        style: TuiStyle::default(),
    }
}

pub fn spacer<M>() -> TuiNode<M> {
    TuiNode::Spacer {
        style: TuiStyle::default(),
    }
}

pub fn grid<M>(columns: u16, children: Vec<TuiNode<M>>) -> TuiNode<M> {
    TuiNode::Grid {
        columns: columns.max(1),
        children,
        style: TuiStyle::default(),
    }
}

pub fn text<M>(content: impl Into<String>) -> TuiNode<M> {
    TuiNode::Text {
        content: content.into(),
        style: TuiStyle::default(),
    }
}

pub fn rich_text<M>(spans: Vec<TuiSpan<M>>) -> TuiNode<M> {
    TuiNode::RichText {
        spans,
        style: TuiStyle::default(),
    }
}

pub fn button<M>(label: impl Into<String>, on_press: Option<M>) -> TuiNode<M> {
    TuiNode::Button {
        label: Some(label.into()),
        child: None,
        on_press,
        disabled: false,
        style: TuiStyle::default(),
    }
}

pub fn button_with_child<M>(child: TuiNode<M>, on_press: Option<M>) -> TuiNode<M> {
    TuiNode::Button {
        label: None,
        child: Some(Box::new(child)),
        on_press,
        disabled: false,
        style: TuiStyle::default(),
    }
}

pub fn input<M>(
    id: impl Into<String>,
    value: impl Into<String>,
    placeholder: impl Into<String>,
    on_change: Option<ValueCallback<String, M>>,
    on_submit: Option<M>,
) -> TuiNode<M> {
    TuiNode::Input {
        id: id.into(),
        value: value.into(),
        placeholder: placeholder.into(),
        masked: false,
        disabled: false,
        on_change,
        on_submit,
        style: TuiStyle::default(),
    }
}

pub fn checkbox<M>(
    label: impl Into<String>,
    checked: bool,
    on_toggle: Option<ValueCallback<bool, M>>,
) -> TuiNode<M> {
    TuiNode::Checkbox {
        label: label.into(),
        checked,
        disabled: false,
        on_toggle,
        style: TuiStyle::default(),
    }
}

pub fn switch<M>(
    label: impl Into<String>,
    checked: bool,
    on_toggle: Option<ValueCallback<bool, M>>,
) -> TuiNode<M> {
    TuiNode::Switch {
        label: label.into(),
        checked,
        disabled: false,
        on_toggle,
        style: TuiStyle::default(),
    }
}

pub fn slider<M>(
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    on_change: Option<ValueCallback<f32, M>>,
) -> TuiNode<M> {
    let (safe_value, lo, hi, safe_step) = sanitize_slider_params(value, min, max, step);
    TuiNode::Slider {
        value: safe_value,
        min: lo,
        max: hi,
        step: safe_step,
        on_change,
        style: TuiStyle::default(),
    }
}

pub fn progress<M>(value: f32, min: f32, max: f32) -> TuiNode<M> {
    TuiNode::Progress {
        value,
        min,
        max,
        label: None,
        style: TuiStyle::default(),
    }
}

pub fn select<M>(
    options: Vec<String>,
    selected: Option<String>,
    on_select: Option<ValueCallback<String, M>>,
) -> TuiNode<M> {
    TuiNode::Select {
        options,
        selected,
        placeholder: "Select...".to_string(),
        on_select,
        style: TuiStyle::default(),
    }
}

pub fn radio<M>(
    label: impl Into<String>,
    value: impl Into<String>,
    selected: bool,
    on_select: Option<ValueCallback<String, M>>,
) -> TuiNode<M> {
    TuiNode::Radio {
        label: label.into(),
        value: value.into(),
        selected,
        on_select,
        style: TuiStyle::default(),
    }
}

pub fn table<M>(headers: Vec<String>, rows: Vec<Vec<String>>) -> TuiNode<M> {
    TuiNode::Table {
        headers,
        rows,
        style: TuiStyle::default(),
    }
}

pub fn markdown<M>(source: impl Into<String>) -> TuiNode<M> {
    TuiNode::Markdown {
        source: source.into(),
        style: TuiStyle::default(),
    }
}

pub fn text_editor<M>(
    id: impl Into<String>,
    value: impl Into<String>,
    on_change: Option<ValueCallback<String, M>>,
) -> TuiNode<M> {
    TuiNode::TextEditor {
        id: id.into(),
        value: value.into(),
        placeholder: String::new(),
        on_change,
        style: TuiStyle::default(),
    }
}

pub fn tooltip<M>(child: TuiNode<M>, tip: impl Into<String>) -> TuiNode<M> {
    TuiNode::Tooltip {
        child: Box::new(child),
        tip: tip.into(),
        style: TuiStyle::default(),
    }
}

pub fn chart<M>(
    title: Option<String>,
    kind: TuiChartKind,
    labels: Vec<String>,
    values: Vec<u64>,
) -> TuiNode<M> {
    TuiNode::Chart {
        title,
        kind,
        labels,
        values,
        style: TuiStyle::default(),
    }
}

pub fn mouse_area<M>(child: TuiNode<M>, on_press: Option<M>) -> TuiNode<M> {
    TuiNode::MouseArea {
        child: Box::new(child),
        on_press,
        on_right_press: None,
        style: TuiStyle::default(),
    }
}

pub fn opaque<M>(child: TuiNode<M>) -> TuiNode<M> {
    TuiNode::Opaque {
        child: Box::new(child),
    }
}

pub fn tui_box<M>(title: Option<String>, border: TuiBorder, child: TuiNode<M>) -> TuiNode<M> {
    let style = TuiStyle {
        border,
        title: title.clone(),
        ..TuiStyle::default()
    };
    TuiNode::TuiBox {
        title,
        border,
        child: Box::new(child),
        style,
    }
}

pub fn tui_list<M>(
    items: Vec<String>,
    selected: Option<usize>,
    on_select: Option<ValueCallback<String, M>>,
) -> TuiNode<M> {
    TuiNode::TuiList {
        items,
        selected,
        selected_value: None,
        title: None,
        highlight_symbol: "▸ ".to_string(),
        on_select,
        on_select_index: None,
        style: TuiStyle::default(),
    }
}

pub fn tui_gauge<M>(ratio: f64, label: Option<String>) -> TuiNode<M> {
    TuiNode::TuiGauge {
        ratio,
        label,
        title: None,
        style: TuiStyle::default(),
    }
}

pub fn tui_status_bar<M>(
    left: impl Into<String>,
    center: impl Into<String>,
    right: impl Into<String>,
) -> TuiNode<M> {
    TuiNode::TuiStatusBar {
        left: left.into(),
        center: center.into(),
        right: right.into(),
        style: TuiStyle::default(),
    }
}

pub fn tui_sparkline<M>(title: Option<String>, data: Vec<u64>) -> TuiNode<M> {
    TuiNode::TuiSparkline {
        title,
        data,
        max: None,
        style: TuiStyle::default(),
    }
}
