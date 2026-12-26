//! Ratatui layout engine, frame renderer, focus ring registrar, and mouse hit-test map.

use std::borrow::Cow;
use std::collections::HashMap;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Bar, BarChart, BarGroup, Block, Borders, Cell, Clear, Gauge, List, ListItem, ListState,
    Paragraph, Row, Sparkline, Table, Wrap,
};
use unicode_width::UnicodeWidthStr;

use crate::markdown::markdown_to_lines;
use crate::style::{TuiAlign, TuiBorder, TuiColor, TuiLength, TuiPadding, TuiStyle};
use crate::widgets::{
    TuiChartKind, TuiNode, TuiSpan, ValueCallback, normalized_ratio, sanitize_slider_params,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SanitizeState {
    Ground,
    Esc,
    EscIntermediate,
    Csi,
    ControlString,
    ControlStringEsc,
}

#[inline]
fn is_stripped_format_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        // BiDi marks, embeddings, overrides, and isolates
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        // Invisible zero-width / BOM format characters (preserving U+200D ZWJ & variation selectors)
        | '\u{200b}' | '\u{2060}' | '\u{feff}'
    )
}

#[inline]
fn is_c1_control_string_introducer(ch: char) -> bool {
    matches!(
        ch,
        '\u{0090}' | '\u{0098}' | '\u{009d}' | '\u{009e}' | '\u{009f}'
    )
}

#[inline]
fn emit_ground_char(out: &mut String, ch: char, preserve_newlines: bool) {
    match ch {
        '\n' | '\u{2028}' | '\u{2029}' => {
            out.push(if preserve_newlines { '\n' } else { ' ' });
        }
        '\t' => out.push_str("    "),
        c if c.is_control() || is_stripped_format_or_bidi(c) => {}
        c => out.push(c),
    }
}

/// Strips ANSI/VT escape sequences (7-bit & 8-bit CSI, OSC, DCS, SOS, PM, APC, and 2-byte/nF ESC),
/// C0/C1/DEL control characters, Unicode BiDi overrides/isolates/marks, and invisible format
/// characters (`U+200B`, `U+2060`, `U+FEFF`) using a flat non-recursive O(n) ECMA-48 / VT500
/// state machine before rendering to a terminal frame.
///
/// Preserves `U+200D` (ZWJ) and variation selectors so compound emoji render intact.
/// When `preserve_newlines` is `true`, `'\n'` is kept (and `U+2028`/`U+2029` normalize to `'\n'`);
/// otherwise line separators become a single space. Tabs (`'\t'`) expand to four spaces.
/// Clean text is returned borrowed without allocating.
pub fn sanitize_terminal_text(input: &str, preserve_newlines: bool) -> Cow<'_, str> {
    let needs_sanitize = input.chars().any(|ch| {
        (ch.is_control() && !(preserve_newlines && ch == '\n'))
            || is_stripped_format_or_bidi(ch)
            || matches!(ch, '\u{2028}' | '\u{2029}')
    });
    if !needs_sanitize {
        return Cow::Borrowed(input);
    }

    let mut out = String::with_capacity(input.len());
    let mut state = SanitizeState::Ground;

    for ch in input.chars() {
        match state {
            SanitizeState::Ground => match ch {
                '\x1b' => state = SanitizeState::Esc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                c => emit_ground_char(&mut out, c, preserve_newlines),
            },
            SanitizeState::Esc => match ch {
                '[' => state = SanitizeState::Csi,
                ']' | 'P' | 'X' | '^' | '_' => state = SanitizeState::ControlString,
                '\x20'..='\x2f' => state = SanitizeState::EscIntermediate,
                '\x30'..='\x7e' | '\x18' | '\x1a' => state = SanitizeState::Ground,
                '\x1b' => state = SanitizeState::Esc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                c => {
                    state = SanitizeState::Ground;
                    emit_ground_char(&mut out, c, preserve_newlines);
                }
            },
            SanitizeState::EscIntermediate => match ch {
                '\x20'..='\x2f' => {}
                '\x30'..='\x7e' | '\x18' | '\x1a' => state = SanitizeState::Ground,
                '\x1b' => state = SanitizeState::Esc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                c => {
                    state = SanitizeState::Ground;
                    emit_ground_char(&mut out, c, preserve_newlines);
                }
            },
            SanitizeState::Csi => match ch {
                '\x20'..='\x3f' => {}
                '\x40'..='\x7e' | '\x18' | '\x1a' => state = SanitizeState::Ground,
                '\x1b' => state = SanitizeState::Esc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                c if c.is_control() => {}
                c => {
                    state = SanitizeState::Ground;
                    emit_ground_char(&mut out, c, preserve_newlines);
                }
            },
            SanitizeState::ControlString => match ch {
                '\x07' | '\u{009c}' | '\x18' | '\x1a' => state = SanitizeState::Ground,
                '\x1b' => state = SanitizeState::ControlStringEsc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                _ => {}
            },
            SanitizeState::ControlStringEsc => match ch {
                '\\' | '\x18' | '\x1a' => state = SanitizeState::Ground,
                '[' => state = SanitizeState::Csi,
                ']' | 'P' | 'X' | '^' | '_' => state = SanitizeState::ControlString,
                '\x20'..='\x2f' => state = SanitizeState::EscIntermediate,
                '\x30'..='\x7e' => state = SanitizeState::Ground,
                '\x1b' => state = SanitizeState::Esc,
                '\u{009b}' => state = SanitizeState::Csi,
                c if is_c1_control_string_introducer(c) => state = SanitizeState::ControlString,
                c => {
                    state = SanitizeState::Ground;
                    emit_ground_char(&mut out, c, preserve_newlines);
                }
            },
        }
    }

    Cow::Owned(out)
}

/// Persistent UI interaction state preserved across rendered frames.
#[derive(Debug, Default, Clone)]
pub struct UiRuntimeState {
    pub focused_index: Option<usize>,
    pub scroll_offset: u16,
    pub list_cursors: HashMap<usize, usize>,
}

/// Interactive action metadata registered for a focusable widget during rendering.
pub enum FocusAction<M> {
    Button(M),
    Input {
        value: String,
        on_change: Option<ValueCallback<String, M>>,
        on_submit: Option<M>,
    },
    TextEditor {
        value: String,
        on_change: Option<ValueCallback<String, M>>,
    },
    Checkbox {
        checked: bool,
        on_toggle: Option<ValueCallback<bool, M>>,
    },
    Switch {
        checked: bool,
        on_toggle: Option<ValueCallback<bool, M>>,
    },
    Slider {
        value: f32,
        min: f32,
        max: f32,
        step: f32,
        on_change: Option<ValueCallback<f32, M>>,
    },
    Select {
        options: Vec<String>,
        selected: Option<String>,
        on_select: Option<ValueCallback<String, M>>,
    },
    Radio {
        value: String,
        on_select: Option<ValueCallback<String, M>>,
    },
    List {
        items: Vec<String>,
        selected_idx: usize,
        on_select: Option<ValueCallback<String, M>>,
        on_select_index: Option<ValueCallback<usize, M>>,
    },
}

impl<M> FocusAction<M> {
    /// Returns `true` when this focusable widget consumes printable characters (e.g. `'q'`).
    pub fn is_text_input(&self) -> bool {
        matches!(self, Self::Input { .. } | Self::TextEditor { .. })
    }
}

/// Focusable widget entry recorded in visual traversal order.
pub struct FocusEntry<M> {
    pub index: usize,
    pub rect: Rect,
    pub action: FocusAction<M>,
}

/// Clickable or opaque hit-test region recorded in paint order.
pub struct HitRegion<M> {
    pub rect: Rect,
    pub opaque: bool,
    pub focus_index: Option<usize>,
    pub on_click: Option<M>,
    pub on_right_click: Option<M>,
}

/// Rendered frame metadata enabling keyboard focus cycling and mouse hit-testing.
pub struct RenderFrameState<M> {
    pub focusables: Vec<FocusEntry<M>>,
    pub hit_regions: Vec<HitRegion<M>>,
    pub max_scroll: u16,
    pub modal_active: bool,
}

impl<M> Default for RenderFrameState<M> {
    fn default() -> Self {
        Self {
            focusables: Vec::new(),
            hit_regions: Vec::new(),
            max_scroll: 0,
            modal_active: false,
        }
    }
}

impl<M> RenderFrameState<M> {
    pub fn contains_point(rect: Rect, x: u16, y: u16) -> bool {
        rect.width > 0
            && rect.height > 0
            && x >= rect.x
            && x < rect.x.saturating_add(rect.width)
            && y >= rect.y
            && y < rect.y.saturating_add(rect.height)
    }
}

struct FrameRenderer<'a, 'f, M> {
    frame: &'a mut Frame<'f>,
    ui: &'a UiRuntimeState,
    state: RenderFrameState<M>,
    in_overlay: bool,
}

impl<'a, 'f, M: Clone> FrameRenderer<'a, 'f, M> {
    fn new(frame: &'a mut Frame<'f>, ui: &'a UiRuntimeState) -> Self {
        Self {
            frame,
            ui,
            state: RenderFrameState::default(),
            in_overlay: false,
        }
    }

    fn next_focus_index(&self) -> usize {
        self.state.focusables.len()
    }

    fn is_focused(&self, focus_index: usize) -> bool {
        self.ui.focused_index == Some(focus_index)
    }

    fn register_focusable(
        &mut self,
        rect: Rect,
        action: FocusAction<M>,
        click_msg: Option<M>,
    ) -> usize {
        let index = self.state.focusables.len();
        self.state.focusables.push(FocusEntry {
            index,
            rect,
            action,
        });
        self.state.hit_regions.push(HitRegion {
            rect,
            opaque: false,
            focus_index: Some(index),
            on_click: click_msg,
            on_right_click: None,
        });
        index
    }

    fn render_node(&mut self, node: &TuiNode<M>, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        match node {
            TuiNode::Empty | TuiNode::Spacer { .. } => {}
            TuiNode::Opaque { child } => {
                let opaque_rect = child.style().map_or(area, |style| clamp_rect(area, style));
                self.state.hit_regions.push(HitRegion {
                    rect: opaque_rect,
                    opaque: true,
                    focus_index: None,
                    on_click: None,
                    on_right_click: None,
                });
                self.render_node(child, area);
            }
            TuiNode::Container { child, style } => self.render_container(child, style, area),
            TuiNode::Column { children, style } => self.render_column(children, style, area),
            TuiNode::Row { children, style } => self.render_row(children, style, area),
            TuiNode::Stack { layers, style } => self.render_stack(layers, style, area),
            TuiNode::ScrollArea {
                id,
                children,
                style,
            } => self.render_scroll_area(id, children, style, area),
            TuiNode::Grid {
                columns,
                children,
                style,
            } => self.render_grid(*columns, children, style, area),
            TuiNode::Divider { vertical, style } => self.render_divider(*vertical, style, area),
            TuiNode::Text { content, style } => self.render_text(content, style, area),
            TuiNode::RichText { spans, style } => self.render_rich_text(spans, style, area),
            TuiNode::Button { .. } => self.render_button(node, area),
            TuiNode::Input { .. } => self.render_input(node, area),
            TuiNode::Checkbox { .. } | TuiNode::Switch { .. } => self.render_toggle(node, area),
            TuiNode::Slider { .. } => self.render_slider(node, area),
            TuiNode::Progress {
                value,
                min,
                max,
                label,
                style,
            } => {
                let ratio = normalized_ratio(*value, *min, *max);
                self.render_gauge(ratio, label.as_deref(), style.title.as_deref(), style, area);
            }
            TuiNode::Select { .. } => self.render_select(node, area),
            TuiNode::Radio { .. } => self.render_radio(node, area),
            TuiNode::Table {
                headers,
                rows,
                style,
            } => self.render_table(headers, rows, style, area),
            TuiNode::Markdown { source, style } => self.render_markdown(source, style, area),
            TuiNode::TextEditor { .. } => self.render_text_editor(node, area),
            TuiNode::Tooltip { child, tip, style } => self.render_tooltip(child, tip, style, area),
            TuiNode::Chart {
                title,
                kind,
                labels,
                values,
                style,
            } => self.render_chart(title.as_deref(), *kind, labels, values, style, area),
            TuiNode::MouseArea {
                child,
                on_press,
                on_right_press,
                style,
            } => {
                let inner = self.apply_box_chrome(area, style, false);
                if on_press.is_some() || on_right_press.is_some() {
                    self.state.hit_regions.push(HitRegion {
                        rect: area,
                        opaque: false,
                        focus_index: None,
                        on_click: on_press.clone(),
                        on_right_click: on_right_press.clone(),
                    });
                }
                self.render_node(child, inner);
            }
            TuiNode::TuiBox {
                title,
                border,
                child,
                style,
            } => {
                let mut merged = style.clone();
                merged.border = *border;
                if title.is_some() {
                    merged.title.clone_from(title);
                }
                let inner = self.apply_box_chrome(area, &merged, false);
                self.render_node(child, inner);
            }
            TuiNode::TuiList { .. } => self.render_tui_list(node, area),
            TuiNode::TuiGauge {
                ratio,
                label,
                title,
                style,
            } => self.render_gauge(*ratio, label.as_deref(), title.as_deref(), style, area),
            TuiNode::TuiStatusBar {
                left,
                center,
                right,
                style,
            } => self.render_status_bar(left, center, right, style, area),
            TuiNode::TuiSparkline {
                title,
                data,
                max,
                style,
            } => self.render_sparkline(title.as_deref(), data, *max, style, area),
        }
    }

    fn render_container(&mut self, child: &TuiNode<M>, style: &TuiStyle, area: Rect) {
        let target = clamp_rect(area, style);
        let is_translucent_backdrop = self.in_overlay
            && !style.has_border()
            && style.bg.is_some_and(TuiColor::is_translucent);
        let effective_style = if is_translucent_backdrop {
            let mut stripped = style.clone();
            stripped.bg = None;
            stripped
        } else {
            style.clone()
        };
        if self.in_overlay && !is_translucent_backdrop && (style.has_border() || style.bg.is_some())
        {
            self.frame.render_widget(Clear, target);
        }
        let inner = self.apply_box_chrome(target, &effective_style, false);
        let child_rect =
            align_child_rect(inner, child, style.align_x, style.align_y, self.in_overlay);
        self.render_node(child, child_rect);
    }

    fn render_column(&mut self, children: &[TuiNode<M>], style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        if children.is_empty() || inner.height == 0 {
            return;
        }
        let constraints: Vec<Constraint> =
            children.iter().map(measure_vertical_constraint).collect();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .spacing(style.spacing)
            .constraints(constraints)
            .split(inner);
        for (child, chunk) in children.iter().zip(chunks.iter()) {
            let child_area = align_child_horizontal(*chunk, child, style.align_x);
            self.render_node(child, child_area);
        }
    }

    fn render_row(&mut self, children: &[TuiNode<M>], style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        if children.is_empty() || inner.width == 0 {
            return;
        }
        let constraints: Vec<Constraint> =
            children.iter().map(measure_horizontal_constraint).collect();
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .spacing(style.spacing)
            .constraints(constraints)
            .split(inner);
        for (child, chunk) in children.iter().zip(chunks.iter()) {
            self.render_node(child, *chunk);
        }
    }

    fn render_stack(&mut self, layers: &[TuiNode<M>], style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        for (idx, layer) in layers.iter().enumerate() {
            if idx == 0 {
                self.render_node(layer, inner);
                continue;
            }
            if layer.is_empty() {
                continue;
            }
            // Active overlay/modal layers trap keyboard focus strictly within the topmost layer.
            self.state.modal_active = true;
            self.state.focusables.clear();
            for region in &mut self.state.hit_regions {
                region.focus_index = None;
            }
            let prev_overlay = self.in_overlay;
            self.in_overlay = true;
            if is_backdrop_overlay(layer) {
                self.render_node(layer, inner);
            } else {
                let popup = centered_popup_rect(inner, layer.style());
                self.frame.render_widget(Clear, popup);
                self.state.hit_regions.push(HitRegion {
                    rect: popup,
                    opaque: true,
                    focus_index: None,
                    on_click: None,
                    on_right_click: None,
                });
                let needs_border = layer.style().is_none_or(|s| !s.has_border());
                let body_area = if needs_border {
                    let block = Block::default()
                        .borders(Borders::ALL)
                        .border_type(ratatui::widgets::BorderType::Rounded);
                    let inner_popup = block.inner(popup);
                    self.frame.render_widget(block, popup);
                    inner_popup
                } else {
                    popup
                };
                self.render_node(layer, body_area);
            }
            self.in_overlay = prev_overlay;
        }
    }

    fn render_scroll_area(
        &mut self,
        _id: &str,
        children: &[TuiNode<M>],
        style: &TuiStyle,
        area: Rect,
    ) {
        let inner = self.apply_box_chrome(area, style, false);
        if children.is_empty() || inner.height == 0 {
            return;
        }
        let max_off = children.len().saturating_sub(1).min(usize::from(u16::MAX)) as u16;
        self.state.max_scroll = self.state.max_scroll.max(max_off);
        let offset = usize::from(self.ui.scroll_offset.min(max_off));
        let visible = &children[offset..];
        let constraints: Vec<Constraint> =
            visible.iter().map(measure_vertical_constraint).collect();
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .spacing(style.spacing)
            .constraints(constraints)
            .split(inner);
        for (child, chunk) in visible.iter().zip(chunks.iter()) {
            self.render_node(child, *chunk);
        }
    }

    fn render_grid(&mut self, columns: u16, children: &[TuiNode<M>], style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        if children.is_empty() || inner.width == 0 || inner.height == 0 {
            return;
        }
        let cols = usize::from(columns.max(1));
        let row_count = children.len().div_ceil(cols);
        let row_constraints = vec![Constraint::Ratio(1, row_count.max(1) as u32); row_count];
        let row_chunks = Layout::default()
            .direction(Direction::Vertical)
            .spacing(style.spacing)
            .constraints(row_constraints)
            .split(inner);

        for (r_idx, row_area) in row_chunks.iter().enumerate() {
            let start = r_idx * cols;
            let end = (start + cols).min(children.len());
            let col_constraints = vec![Constraint::Ratio(1, cols as u32); cols];
            let col_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .spacing(style.spacing)
                .constraints(col_constraints)
                .split(*row_area);
            for (c_idx, child) in children[start..end].iter().enumerate() {
                self.render_node(child, col_chunks[c_idx]);
            }
        }
    }

    fn render_divider(&mut self, vertical: bool, style: &TuiStyle, area: Rect) {
        let div_style = if style.fg.is_some() {
            style.to_ratatui_style()
        } else {
            style.to_ratatui_style().fg(Color::DarkGray)
        };
        if vertical {
            let lines: Vec<Line<'static>> = (0..area.height)
                .map(|_| Line::from(Span::styled("│", div_style)))
                .collect();
            self.frame.render_widget(Paragraph::new(lines), area);
        } else {
            let bar = "─".repeat(usize::from(area.width));
            self.frame.render_widget(
                Paragraph::new(Line::from(Span::styled(bar, div_style))),
                area,
            );
        }
    }

    fn render_text(&mut self, content: &str, style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        let align = style.align_x.unwrap_or(TuiAlign::Start).to_ratatui();
        let clean = sanitize_terminal_text(content, true);
        let para = Paragraph::new(clean.as_ref())
            .style(style.to_ratatui_style())
            .alignment(align)
            .wrap(Wrap { trim: false });
        self.frame.render_widget(para, inner);
    }

    fn render_rich_text(&mut self, spans: &[TuiSpan<M>], style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        let base_style = style.to_ratatui_style();
        let mut ratatui_spans = Vec::with_capacity(spans.len());
        let mut x_cursor = inner.x;

        for span in spans {
            let mut s_style = base_style.patch(span.style.to_ratatui_style());
            let clean_text = sanitize_terminal_text(&span.text, false);
            let width =
                UnicodeWidthStr::width(clean_text.as_ref()).min(usize::from(u16::MAX)) as u16;
            if let Some(msg) = &span.on_press {
                let focus_idx = self.next_focus_index();
                let focused = self.is_focused(focus_idx);
                if focused {
                    s_style = s_style.add_modifier(Modifier::REVERSED);
                } else {
                    s_style = s_style.add_modifier(Modifier::UNDERLINED);
                }
                let span_rect = Rect {
                    x: x_cursor.min(inner.x.saturating_add(inner.width.saturating_sub(1))),
                    y: inner.y,
                    width: width.min(inner.width),
                    height: 1.min(inner.height),
                };
                self.register_focusable(
                    span_rect,
                    FocusAction::Button(msg.clone()),
                    Some(msg.clone()),
                );
            }
            x_cursor = x_cursor.saturating_add(width);
            ratatui_spans.push(Span::styled(clean_text.into_owned(), s_style));
        }

        let align = style.align_x.unwrap_or(TuiAlign::Start).to_ratatui();
        let para = Paragraph::new(Line::from(ratatui_spans))
            .alignment(align)
            .wrap(Wrap { trim: false });
        self.frame.render_widget(para, inner);
    }

    fn render_button(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::Button {
            label,
            child,
            on_press,
            disabled,
            style,
        } = node
        else {
            return;
        };
        let focused = if !*disabled {
            if let Some(msg) = on_press {
                let idx = self.register_focusable(
                    area,
                    FocusAction::Button(msg.clone()),
                    Some(msg.clone()),
                );
                self.is_focused(idx)
            } else {
                false
            }
        } else {
            false
        };

        let raw_label = label
            .clone()
            .or_else(|| child.as_deref().map(TuiNode::plain_text))
            .unwrap_or_default();
        let text_label = sanitize_terminal_text(&raw_label, false);

        let mut btn_style = style.to_ratatui_style();
        if *disabled {
            btn_style = btn_style.add_modifier(Modifier::DIM);
        } else if focused {
            btn_style = btn_style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
        }

        let inner = self.apply_box_chrome(area, style, focused);
        let rendered = if focused {
            format!("[> {text_label} <]")
        } else {
            format!("[ {text_label} ]")
        };
        let align = style.align_x.unwrap_or(TuiAlign::Center).to_ratatui();
        self.frame.render_widget(
            Paragraph::new(rendered).style(btn_style).alignment(align),
            inner,
        );
    }

    fn render_input(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::Input {
            value,
            placeholder,
            masked,
            disabled,
            on_change,
            on_submit,
            style,
            ..
        } = node
        else {
            return;
        };
        let focused = if !*disabled {
            let idx = self.register_focusable(
                area,
                FocusAction::Input {
                    value: value.clone(),
                    on_change: on_change.clone(),
                    on_submit: on_submit.clone(),
                },
                None,
            );
            self.is_focused(idx)
        } else {
            false
        };

        let mut effective_style = style.clone();
        if area.height >= 3 && effective_style.border == TuiBorder::None {
            effective_style.border = TuiBorder::Plain;
        }
        let inner = self.apply_box_chrome(area, &effective_style, focused);

        let (display, text_style) = if value.is_empty() {
            let cursor = if focused { "▏" } else { "" };
            let clean_placeholder = sanitize_terminal_text(placeholder, false);
            (
                format!("{cursor}{clean_placeholder}"),
                style.to_ratatui_style().fg(Color::DarkGray),
            )
        } else {
            let clean_val = sanitize_terminal_text(value, false);
            let shown = if *masked {
                "•".repeat(clean_val.chars().count())
            } else {
                clean_val.into_owned()
            };
            let mut s = style.to_ratatui_style();
            if focused {
                s = s.add_modifier(Modifier::BOLD);
            }
            (if focused { format!("{shown}_") } else { shown }, s)
        };

        self.frame
            .render_widget(Paragraph::new(display).style(text_style), inner);
    }

    fn render_toggle(&mut self, node: &TuiNode<M>, area: Rect) {
        let (label, checked, disabled, on_toggle, style, on_glyph, off_glyph, is_checkbox) =
            match node {
                TuiNode::Checkbox {
                    label,
                    checked,
                    disabled,
                    on_toggle,
                    style,
                } => (
                    label, *checked, *disabled, on_toggle, style, "[x]", "[ ]", true,
                ),
                TuiNode::Switch {
                    label,
                    checked,
                    disabled,
                    on_toggle,
                    style,
                } => (
                    label, *checked, *disabled, on_toggle, style, "[ON]", "[OFF]", false,
                ),
                _ => return,
            };

        let focused = if !disabled {
            let click_msg = on_toggle.as_ref().map(|cb| cb(!checked));
            let action = if is_checkbox {
                FocusAction::Checkbox {
                    checked,
                    on_toggle: on_toggle.clone(),
                }
            } else {
                FocusAction::Switch {
                    checked,
                    on_toggle: on_toggle.clone(),
                }
            };
            let idx = self.register_focusable(area, action, click_msg);
            self.is_focused(idx)
        } else {
            false
        };

        let glyph = if checked { on_glyph } else { off_glyph };
        let clean_label = sanitize_terminal_text(label, false);
        let text = if clean_label.is_empty() {
            glyph.to_string()
        } else {
            format!("{glyph} {clean_label}")
        };
        let mut s = style.to_ratatui_style();
        if disabled {
            s = s.add_modifier(Modifier::DIM);
        } else if focused {
            s = s.add_modifier(Modifier::REVERSED);
        }
        let inner = self.apply_box_chrome(area, style, focused);
        self.frame
            .render_widget(Paragraph::new(text).style(s), inner);
    }

    fn render_slider(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::Slider {
            value,
            min,
            max,
            step,
            on_change,
            style,
        } = node
        else {
            return;
        };
        let (safe_value, lo, hi, safe_step) = sanitize_slider_params(*value, *min, *max, *step);
        let idx = self.register_focusable(
            area,
            FocusAction::Slider {
                value: safe_value,
                min: lo,
                max: hi,
                step: safe_step,
                on_change: on_change.clone(),
            },
            None,
        );
        let focused = self.is_focused(idx);
        let inner = self.apply_box_chrome(area, style, focused);
        let ratio = normalized_ratio(safe_value, lo, hi);
        let bar_len = usize::from(inner.width.saturating_sub(10)).max(6);
        let filled = ((ratio * bar_len as f64).round() as usize).min(bar_len);
        let bar = format!(
            "[{}{}] {:.0}",
            "=".repeat(filled),
            "-".repeat(bar_len - filled),
            safe_value
        );
        let mut s = style.to_ratatui_style();
        if focused {
            s = s.add_modifier(Modifier::REVERSED);
        }
        self.frame
            .render_widget(Paragraph::new(bar).style(s), inner);
    }

    fn render_select(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::Select {
            options,
            selected,
            placeholder,
            on_select,
            style,
        } = node
        else {
            return;
        };
        let next_opt = next_option(options, selected.as_deref());
        let click_msg = next_opt.and_then(|opt| on_select.as_ref().map(|cb| cb(opt)));
        let idx = self.register_focusable(
            area,
            FocusAction::Select {
                options: options.clone(),
                selected: selected.clone(),
                on_select: on_select.clone(),
            },
            click_msg,
        );
        let focused = self.is_focused(idx);
        let inner = self.apply_box_chrome(area, style, focused);
        let current = selected
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(placeholder.as_str());
        let clean_current = sanitize_terminal_text(current, false);
        let label = format!("▾ {clean_current}");
        let mut s = style.to_ratatui_style();
        if focused {
            s = s.add_modifier(Modifier::REVERSED);
        }
        self.frame
            .render_widget(Paragraph::new(label).style(s), inner);
    }

    fn render_radio(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::Radio {
            label,
            value,
            selected,
            on_select,
            style,
        } = node
        else {
            return;
        };
        let click_msg = on_select.as_ref().map(|cb| cb(value.clone()));
        let idx = self.register_focusable(
            area,
            FocusAction::Radio {
                value: value.clone(),
                on_select: on_select.clone(),
            },
            click_msg,
        );
        let focused = self.is_focused(idx);
        let inner = self.apply_box_chrome(area, style, focused);
        let glyph = if *selected { "(•)" } else { "( )" };
        let clean_label = sanitize_terminal_text(label, false);
        let mut s = style.to_ratatui_style();
        if focused {
            s = s.add_modifier(Modifier::REVERSED);
        }
        self.frame.render_widget(
            Paragraph::new(format!("{glyph} {clean_label}")).style(s),
            inner,
        );
    }

    fn render_table(
        &mut self,
        headers: &[String],
        rows: &[Vec<String>],
        style: &TuiStyle,
        area: Rect,
    ) {
        let inner = self.apply_box_chrome(area, style, false);
        let col_count = headers
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        let widths = vec![Constraint::Ratio(1, col_count as u32); col_count];
        let header_row = Row::new(headers.iter().map(|h| {
            Cell::from(sanitize_terminal_text(h, false).into_owned())
                .style(Style::default().add_modifier(Modifier::BOLD))
        }));
        let body_rows: Vec<Row<'_>> = rows
            .iter()
            .map(|r| {
                Row::new(
                    r.iter()
                        .map(|c| Cell::from(sanitize_terminal_text(c, false).into_owned())),
                )
            })
            .collect();
        let table_widget = Table::new(body_rows, widths)
            .header(header_row)
            .style(style.to_ratatui_style())
            .column_spacing(1);
        self.frame.render_widget(table_widget, inner);
    }

    fn render_markdown(&mut self, source: &str, style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        let lines = markdown_to_lines(source, style.to_ratatui_style());
        let max_md_scroll = lines
            .len()
            .saturating_sub(usize::from(inner.height))
            .min(usize::from(u16::MAX)) as u16;
        self.state.max_scroll = self.state.max_scroll.max(max_md_scroll);
        let clamped_scroll = self.ui.scroll_offset.min(max_md_scroll);
        let para = Paragraph::new(lines)
            .scroll((clamped_scroll, 0))
            .wrap(Wrap { trim: false });
        self.frame.render_widget(para, inner);
    }

    fn render_text_editor(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::TextEditor {
            value,
            placeholder,
            on_change,
            style,
            ..
        } = node
        else {
            return;
        };
        let idx = self.register_focusable(
            area,
            FocusAction::TextEditor {
                value: value.clone(),
                on_change: on_change.clone(),
            },
            None,
        );
        let focused = self.is_focused(idx);
        let mut effective = style.clone();
        if effective.border == TuiBorder::None {
            effective.border = TuiBorder::Plain;
        }
        let inner = self.apply_box_chrome(area, &effective, focused);
        let content = if value.is_empty() {
            sanitize_terminal_text(placeholder, true).into_owned()
        } else {
            let clean_val = sanitize_terminal_text(value, true);
            if focused {
                format!("{clean_val}_")
            } else {
                clean_val.into_owned()
            }
        };
        let para = Paragraph::new(content)
            .style(style.to_ratatui_style())
            .wrap(Wrap { trim: false });
        self.frame.render_widget(para, inner);
    }

    fn render_tooltip(&mut self, child: &TuiNode<M>, tip: &str, style: &TuiStyle, area: Rect) {
        let inner = self.apply_box_chrome(area, style, false);
        let clean_tip = sanitize_terminal_text(tip, false);
        if inner.height >= 2 && !clean_tip.is_empty() {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(1), Constraint::Length(1)])
                .split(inner);
            self.render_node(child, chunks[0]);
            self.frame.render_widget(
                Paragraph::new(format!("({clean_tip})"))
                    .style(Style::default().fg(Color::DarkGray)),
                chunks[1],
            );
        } else {
            self.render_node(child, inner);
        }
    }

    fn render_chart(
        &mut self,
        title: Option<&str>,
        kind: TuiChartKind,
        labels: &[String],
        values: &[u64],
        style: &TuiStyle,
        area: Rect,
    ) {
        match kind {
            TuiChartKind::Sparkline => self.render_sparkline(title, values, None, style, area),
            TuiChartKind::Bar => {
                let mut merged = style.clone();
                if let Some(t) = title {
                    merged.title = Some(t.to_string());
                    if merged.border == TuiBorder::None {
                        merged.border = TuiBorder::Plain;
                    }
                }
                let inner = self.apply_box_chrome(area, &merged, false);
                let bars: Vec<Bar<'_>> = values
                    .iter()
                    .enumerate()
                    .map(|(idx, &val)| {
                        let raw_lbl = labels.get(idx).map(String::as_str).unwrap_or("");
                        let clean_lbl = sanitize_terminal_text(raw_lbl, false).into_owned();
                        Bar::default().value(val).label(Line::from(clean_lbl))
                    })
                    .collect();
                let chart_widget = BarChart::default()
                    .data(BarGroup::default().bars(&bars))
                    .bar_width(3)
                    .bar_gap(1)
                    .bar_style(
                        Style::default().fg(style.fg.map_or(Color::Cyan, |c| c.to_ratatui())),
                    );
                self.frame.render_widget(chart_widget, inner);
            }
        }
    }

    fn render_tui_list(&mut self, node: &TuiNode<M>, area: Rect) {
        let TuiNode::TuiList {
            items,
            selected,
            selected_value,
            title,
            highlight_symbol,
            on_select,
            on_select_index,
            style,
        } = node
        else {
            return;
        };
        let focus_idx = self.next_focus_index();
        let resolved_selected = (*selected)
            .or_else(|| {
                selected_value
                    .as_deref()
                    .and_then(|val| items.iter().position(|item| item == val))
            })
            .or_else(|| self.ui.list_cursors.get(&focus_idx).copied())
            .map(|idx| idx.min(items.len().saturating_sub(1)))
            .unwrap_or(0);

        let click_msg = if items.is_empty() {
            None
        } else {
            items
                .get(resolved_selected)
                .and_then(|item| on_select.as_ref().map(|cb| cb(item.clone())))
                .or_else(|| on_select_index.as_ref().map(|cb| cb(resolved_selected)))
        };

        let idx = self.register_focusable(
            area,
            FocusAction::List {
                items: items.clone(),
                selected_idx: resolved_selected,
                on_select: on_select.clone(),
                on_select_index: on_select_index.clone(),
            },
            click_msg,
        );
        let focused = self.is_focused(idx);

        let mut merged = style.clone();
        if let Some(t) = title {
            merged.title = Some(t.clone());
            if merged.border == TuiBorder::None {
                merged.border = TuiBorder::Plain;
            }
        }
        let inner = self.apply_box_chrome(area, &merged, focused);

        let list_items: Vec<ListItem<'_>> = items
            .iter()
            .map(|item| ListItem::new(sanitize_terminal_text(item, false).into_owned()))
            .collect();
        let highlight_style = if focused {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        };
        let clean_sym = sanitize_terminal_text(highlight_symbol, false);

        let list = List::new(list_items)
            .style(style.to_ratatui_style())
            .highlight_symbol(clean_sym.as_ref())
            .highlight_style(highlight_style);
        let mut list_state = ListState::default();
        if !items.is_empty() {
            list_state.select(Some(resolved_selected));
        }
        self.frame
            .render_stateful_widget(list, inner, &mut list_state);
    }

    fn render_gauge(
        &mut self,
        ratio: f64,
        label: Option<&str>,
        title: Option<&str>,
        style: &TuiStyle,
        area: Rect,
    ) {
        let clamped = if ratio.is_finite() {
            ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut merged = style.clone();
        if let Some(t) = title {
            merged.title = Some(t.to_string());
            if merged.border == TuiBorder::None {
                merged.border = TuiBorder::Plain;
            }
        }
        let inner = self.apply_box_chrome(area, &merged, false);
        let label_text = label
            .map(|l| sanitize_terminal_text(l, false).into_owned())
            .unwrap_or_else(|| format!("{:.0}%", clamped * 100.0));
        let gauge_style = Style::default()
            .fg(style.fg.map_or(Color::Cyan, |c| c.to_ratatui()))
            .bg(style.bg.map_or(Color::DarkGray, |c| c.to_ratatui()));
        let widget = Gauge::default()
            .ratio(clamped)
            .label(label_text)
            .gauge_style(gauge_style);
        self.frame.render_widget(widget, inner);
    }

    fn render_status_bar(
        &mut self,
        left: &str,
        center: &str,
        right: &str,
        style: &TuiStyle,
        area: Rect,
    ) {
        let bar_style = if style.bg.is_none() && style.fg.is_none() {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            style.to_ratatui_style()
        };
        let bar_area = Rect {
            height: area.height.min(1),
            ..area
        };
        let chunks = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Fill(1),
                Constraint::Fill(1),
                Constraint::Fill(1),
            ])
            .split(bar_area);
        let clean_left = sanitize_terminal_text(left, false);
        let clean_center = sanitize_terminal_text(center, false);
        let clean_right = sanitize_terminal_text(right, false);
        self.frame.render_widget(
            Paragraph::new(clean_left.as_ref()).style(bar_style),
            chunks[0],
        );
        self.frame.render_widget(
            Paragraph::new(clean_center.as_ref())
                .style(bar_style)
                .alignment(ratatui::layout::Alignment::Center),
            chunks[1],
        );
        self.frame.render_widget(
            Paragraph::new(clean_right.as_ref())
                .style(bar_style)
                .alignment(ratatui::layout::Alignment::Right),
            chunks[2],
        );
    }

    fn render_sparkline(
        &mut self,
        title: Option<&str>,
        data: &[u64],
        max: Option<u64>,
        style: &TuiStyle,
        area: Rect,
    ) {
        let mut merged = style.clone();
        if let Some(t) = title {
            merged.title = Some(t.to_string());
            if merged.border == TuiBorder::None {
                merged.border = TuiBorder::Plain;
            }
        }
        let inner = self.apply_box_chrome(area, &merged, false);
        let spark_style = if style.fg.is_some() {
            style.to_ratatui_style()
        } else {
            style.to_ratatui_style().fg(Color::Green)
        };
        let mut widget = Sparkline::default().data(data).style(spark_style);
        if let Some(m) = max {
            widget = widget.max(m);
        }
        self.frame.render_widget(widget, inner);
    }

    fn apply_box_chrome(&mut self, area: Rect, style: &TuiStyle, focused: bool) -> Rect {
        let has_border = style.has_border();
        let has_bg = style.bg.is_some();
        let has_title = style.title.is_some();

        let after_block = if has_border || has_bg || has_title {
            let mut block = Block::default().style(style.to_ratatui_style());
            if has_border {
                let mut border_style = Style::default();
                if focused {
                    border_style = border_style.fg(Color::Cyan).add_modifier(Modifier::BOLD);
                } else if let Some(bc) = style.border_color {
                    border_style = border_style.fg(bc.to_ratatui());
                }
                block = block
                    .borders(style.border_sides.to_ratatui_borders())
                    .border_style(border_style);
                if let Some(bt) = style.border.to_border_type() {
                    block = block.border_type(bt);
                }
            }
            if let Some(title) = &style.title {
                let clean_title = sanitize_terminal_text(title, false).into_owned();
                block = block.title(clean_title);
            }
            let inner = block.inner(area);
            self.frame.render_widget(block, area);
            inner
        } else {
            area
        };

        apply_padding(after_block, style.padding)
    }
}

/// Renders a declarative [`TuiNode`] tree onto `frame` within `area`, returning focus and hit-test state.
pub fn render_tree<M: Clone>(
    node: &TuiNode<M>,
    frame: &mut Frame<'_>,
    area: Rect,
    ui_state: &UiRuntimeState,
) -> RenderFrameState<M> {
    let mut renderer = FrameRenderer::new(frame, ui_state);
    renderer.render_node(node, area);
    renderer.state
}

fn apply_padding(area: Rect, pad: TuiPadding) -> Rect {
    let left = pad.left.min(area.width);
    let right = pad.right.min(area.width.saturating_sub(left));
    let top = pad.top.min(area.height);
    let bottom = pad.bottom.min(area.height.saturating_sub(top));
    Rect {
        x: area.x.saturating_add(left),
        y: area.y.saturating_add(top),
        width: area.width.saturating_sub(left + right),
        height: area.height.saturating_sub(top + bottom),
    }
}

fn clamp_rect(area: Rect, style: &TuiStyle) -> Rect {
    let width = style
        .max_width
        .map_or(area.width, |mw| area.width.min(mw.max(1)));
    let height = style
        .max_height
        .map_or(area.height, |mh| area.height.min(mh.max(1)));
    Rect {
        x: area.x,
        y: area.y,
        width,
        height,
    }
}

fn align_child_rect<M>(
    area: Rect,
    child: &TuiNode<M>,
    align_x: Option<TuiAlign>,
    align_y: Option<TuiAlign>,
    in_overlay: bool,
) -> Rect {
    if in_overlay
        && matches!(align_x, Some(TuiAlign::Center))
        && matches!(align_y, Some(TuiAlign::Center))
    {
        return centered_popup_rect(area, child.style());
    }
    align_child_horizontal(area, child, align_x)
}

fn align_child_horizontal<M>(area: Rect, child: &TuiNode<M>, align_x: Option<TuiAlign>) -> Rect {
    let Some(style) = child.style() else {
        return area;
    };
    let target_w = match style.width {
        Some(TuiLength::Fixed(w)) => w.min(area.width),
        _ => style.max_width.map_or(area.width, |mw| mw.min(area.width)),
    };
    if target_w >= area.width {
        return area;
    }
    let dx = match align_x.unwrap_or(TuiAlign::Start) {
        TuiAlign::Start => 0,
        TuiAlign::Center => (area.width - target_w) / 2,
        TuiAlign::End => area.width - target_w,
    };
    Rect {
        x: area.x.saturating_add(dx),
        width: target_w,
        ..area
    }
}

fn centered_popup_rect(area: Rect, style: Option<&TuiStyle>) -> Rect {
    let default_w = ((u32::from(area.width) * 70) / 100) as u16;
    let default_h = ((u32::from(area.height) * 55) / 100) as u16;
    let w = style
        .and_then(|s| match s.width {
            Some(TuiLength::Fixed(fixed)) => Some(fixed.max(1)),
            _ => s.max_width,
        })
        .unwrap_or(default_w.max(24))
        .min(area.width);
    let h = style
        .and_then(|s| match s.height {
            Some(TuiLength::Fixed(fixed)) => Some(fixed.max(1)),
            _ => s.max_height,
        })
        .unwrap_or(default_h.max(7))
        .min(area.height);
    Rect {
        x: area.x.saturating_add(area.width.saturating_sub(w) / 2),
        y: area.y.saturating_add(area.height.saturating_sub(h) / 2),
        width: w,
        height: h,
    }
}

fn is_backdrop_overlay<M>(node: &TuiNode<M>) -> bool {
    match node {
        TuiNode::Opaque { child } | TuiNode::MouseArea { child, .. } => is_backdrop_overlay(child),
        TuiNode::Container { style, .. } => {
            matches!(style.align_x, Some(TuiAlign::Center))
                && matches!(style.align_y, Some(TuiAlign::Center))
        }
        _ => false,
    }
}

fn measure_vertical_constraint<M>(node: &TuiNode<M>) -> Constraint {
    if let Some(style) = node.style() {
        match style.height {
            Some(TuiLength::Fixed(h)) => return Constraint::Length(h.max(1)),
            Some(TuiLength::Fill) => return Constraint::Fill(1),
            Some(TuiLength::Portion(p)) => return Constraint::Fill(p.max(1)),
            Some(TuiLength::Shrink) | None => {}
        }
    }
    let chrome_v = node.style().map_or(0, |s| {
        (if s.has_border() { 2 } else { 0 }) + s.padding.top + s.padding.bottom
    });

    match node {
        TuiNode::Empty => Constraint::Length(0),
        TuiNode::Spacer { .. } => Constraint::Fill(1),
        TuiNode::Divider {
            vertical: false, ..
        }
        | TuiNode::TuiStatusBar { .. } => Constraint::Length(1),
        TuiNode::Text { content, .. } => {
            let clean = sanitize_terminal_text(content, true);
            let lines = clean.lines().count().max(1).min(usize::from(u16::MAX)) as u16;
            Constraint::Length(lines.saturating_add(chrome_v))
        }
        TuiNode::RichText { .. }
        | TuiNode::Button { .. }
        | TuiNode::Checkbox { .. }
        | TuiNode::Switch { .. }
        | TuiNode::Slider { .. }
        | TuiNode::Progress { .. }
        | TuiNode::Select { .. }
        | TuiNode::Radio { .. } => Constraint::Length(1u16.saturating_add(chrome_v)),
        TuiNode::TuiGauge { title, .. } => {
            let border_v = if title.is_some() { 2 } else { chrome_v };
            Constraint::Length(1u16.saturating_add(border_v))
        }
        TuiNode::Input { .. } => Constraint::Length(if chrome_v > 0 { 1 + chrome_v } else { 1 }),
        TuiNode::Row { children, .. } => {
            let mut max_fixed = 1u16;
            for c in children {
                if matches!(c, TuiNode::Spacer { .. }) {
                    continue;
                }
                match measure_vertical_constraint(c) {
                    Constraint::Length(n) => max_fixed = max_fixed.max(n),
                    Constraint::Fill(_) | Constraint::Min(_) => return Constraint::Fill(1),
                    _ => {}
                }
            }
            Constraint::Length(max_fixed.saturating_add(chrome_v))
        }
        TuiNode::TuiSparkline { title, .. } | TuiNode::Chart { title, .. } => {
            let extra = if title.is_some() { 2 } else { chrome_v };
            Constraint::Length(3u16.saturating_add(extra))
        }
        TuiNode::Tooltip { child, .. } => match measure_vertical_constraint(child) {
            Constraint::Length(n) => Constraint::Length(n.saturating_add(1)),
            other => other,
        },
        TuiNode::TuiBox {
            child,
            border,
            style,
            ..
        } => {
            let border_v = if *border != TuiBorder::None { 2 } else { 0 };
            let pad_v = style.padding.top + style.padding.bottom;
            match measure_vertical_constraint(child) {
                Constraint::Length(n) => {
                    Constraint::Length(n.saturating_add(border_v).saturating_add(pad_v))
                }
                _ => Constraint::Fill(1),
            }
        }
        TuiNode::Container { child, .. }
        | TuiNode::MouseArea { child, .. }
        | TuiNode::Opaque { child } => match measure_vertical_constraint(child) {
            Constraint::Length(n) => Constraint::Length(n.saturating_add(chrome_v)),
            _ => Constraint::Fill(1),
        },
        TuiNode::ScrollArea { .. }
        | TuiNode::Table { .. }
        | TuiNode::Markdown { .. }
        | TuiNode::TextEditor { .. }
        | TuiNode::TuiList { .. }
        | TuiNode::Column { .. }
        | TuiNode::Stack { .. }
        | TuiNode::Grid { .. }
        | TuiNode::Divider { vertical: true, .. } => Constraint::Fill(1),
    }
}

fn measure_horizontal_constraint<M>(node: &TuiNode<M>) -> Constraint {
    if let Some(style) = node.style() {
        match style.width {
            Some(TuiLength::Fixed(w)) => return Constraint::Length(w.max(1)),
            Some(TuiLength::Fill) => return Constraint::Fill(1),
            Some(TuiLength::Portion(p)) => return Constraint::Fill(p.max(1)),
            Some(TuiLength::Shrink) | None => {}
        }
    }
    match node {
        TuiNode::Empty => Constraint::Length(0),
        TuiNode::Spacer { .. } => Constraint::Fill(1),
        TuiNode::Divider { vertical: true, .. } => Constraint::Length(1),
        TuiNode::Text { content, .. } => {
            let clean = sanitize_terminal_text(content, true);
            let w = clean
                .lines()
                .map(UnicodeWidthStr::width)
                .max()
                .unwrap_or(1)
                .min(usize::from(u16::MAX)) as u16;
            Constraint::Length(w.max(1))
        }
        TuiNode::Button { label, child, .. } => {
            let text_len = label.as_ref().map_or_else(
                || {
                    child.as_deref().map_or(0, |c| {
                        let raw = c.plain_text();
                        UnicodeWidthStr::width(sanitize_terminal_text(&raw, false).as_ref())
                    })
                },
                |s| UnicodeWidthStr::width(sanitize_terminal_text(s, false).as_ref()),
            );
            Constraint::Length((text_len.min(usize::from(u16::MAX)) as u16).saturating_add(6))
        }
        TuiNode::Checkbox { label, .. } | TuiNode::Radio { label, .. } => {
            let clean = sanitize_terminal_text(label, false);
            let w = UnicodeWidthStr::width(clean.as_ref()).min(usize::from(u16::MAX)) as u16;
            Constraint::Length(w.saturating_add(5))
        }
        TuiNode::Switch { label, .. } => {
            let clean = sanitize_terminal_text(label, false);
            let w = UnicodeWidthStr::width(clean.as_ref()).min(usize::from(u16::MAX)) as u16;
            Constraint::Length(w.saturating_add(6))
        }
        _ => Constraint::Fill(1),
    }
}

pub(crate) fn next_option(options: &[String], current: Option<&str>) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    let idx = current
        .and_then(|cur| options.iter().position(|o| o == cur))
        .map_or(0, |i| (i + 1) % options.len());
    Some(options[idx].clone())
}

pub(crate) fn prev_option(options: &[String], current: Option<&str>) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    let idx = current
        .and_then(|cur| options.iter().position(|o| o == cur))
        .map_or(options.len() - 1, |i| {
            (i + options.len() - 1) % options.len()
        });
    Some(options[idx].clone())
}
