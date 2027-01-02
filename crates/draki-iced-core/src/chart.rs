//! Thin Iced 0.14 GPU Canvas adapter powered by the engine-agnostic [`draki_chart`] kernel.

use std::fmt;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use draki_chart::{
    AxisScale, AxisSide, AxisSpec, ChartClickEvent, ChartColor, ChartKind, ChartScene, ChartSeries,
    ChartSpec, ChartState, CurveMode, DrawCommand, LegendHitItem, LegendPosition, NumericScale,
    PathCmd, Point, Rect, RefAxis, ReferenceBand, ReferenceLine, SeriesKind, Size, StackingMode,
    StrokeStyle, TextAlignH, TextAlignV, ValueFormat, ValueNotation, apply_chart_override,
    build_live_chart_snapshot, default_dark_palette, default_light_palette, effective_chart_spec,
    effective_chart_spec_cow, render_chart_scene, render_chart_scene_with_cursor, scene_to_svg,
    snapshot_matches_spec,
};

/// Backwards-compatible alias for [`ChartKind`].
pub type DrakiChartKind = ChartKind;
/// Backwards-compatible alias for [`ChartSeries`].
pub type DrakiChartSeries = ChartSeries;

type ClickMapper<Message> = Box<dyn Fn(ChartClickEvent) -> Message>;

/// Iced 0.14 `canvas::Program` wrapping a [`ChartSpec`] with optional DevTools ID and click callback.
pub struct DrakiChartProgram<Message = ()> {
    pub spec: ChartSpec,
    pub debug_id: Option<String>,
    on_point_click: Option<ClickMapper<Message>>,
}

impl<Message> fmt::Debug for DrakiChartProgram<Message> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DrakiChartProgram")
            .field("spec", &self.spec)
            .field("debug_id", &self.debug_id)
            .field("has_on_point_click", &self.on_point_click.is_some())
            .finish()
    }
}

impl<Message> DrakiChartProgram<Message> {
    pub fn new(spec: ChartSpec) -> Self {
        Self {
            spec,
            debug_id: None,
            on_point_click: None,
        }
    }

    pub fn with_debug_id(mut self, debug_id: impl Into<String>) -> Self {
        self.debug_id = Some(debug_id.into());
        self
    }

    pub fn on_point_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(ChartClickEvent) -> Message + 'static,
    {
        self.on_point_click = Some(Box::new(handler));
        self
    }
}

const THEME_UNOBSERVED: u8 = 0;
const THEME_LIGHT: u8 = 1;
const THEME_DARK: u8 = 2;

/// Layout-level cache key (independent of cursor position) for reusing hit-test geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChartLayoutKey {
    spec_hash: u64,
    size_bits: (u32, u32),
    is_dark: bool,
    progress_bits: u32,
    data_anim_bits: u32,
    data_revision: u64,
    zoom_bits: (u32, u32),
    hidden_series_hash: u64,
}

/// Full scene & GPU geometry cache key (layout + live cursor position).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChartSceneCacheKey {
    layout: ChartLayoutKey,
    hover_bits: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
struct CachedChartScene {
    key: ChartSceneCacheKey,
    scene: Arc<ChartScene>,
}

/// Persistent Iced canvas state wrapping the engine-agnostic [`ChartState`].
#[derive(Debug)]
pub struct DrakiChartState {
    pub inner: ChartState,
    last_tick: Option<iced::time::Instant>,
    last_click_at: Option<iced::time::Instant>,
    data_revision: u64,
    theme_mode: AtomicU8,
    last_reported_snapshot: Mutex<Option<draki_runtime::chart_debug::LiveChartSnapshot>>,
    geometry_cache: iced::widget::canvas::Cache,
    scene_cache: Mutex<Option<CachedChartScene>>,
    last_drawn_key: Mutex<Option<ChartSceneCacheKey>>,
}

impl Default for DrakiChartState {
    fn default() -> Self {
        Self {
            inner: ChartState::default(),
            last_tick: None,
            last_click_at: None,
            data_revision: 0,
            theme_mode: AtomicU8::new(THEME_UNOBSERVED),
            last_reported_snapshot: Mutex::new(None),
            geometry_cache: iced::widget::canvas::Cache::default(),
            scene_cache: Mutex::new(None),
            last_drawn_key: Mutex::new(None),
        }
    }
}

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(320);

impl DrakiChartState {
    fn tick(&mut self, spec: &ChartSpec, now: iced::time::Instant) -> bool {
        let data_changed = self.inner.sync_spec(spec);
        if data_changed {
            self.data_revision = self.data_revision.wrapping_add(1);
        }
        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.0);
        let running = self.inner.tick(spec.animate, dt) || data_changed;
        self.last_tick = if running { Some(now) } else { None };
        running
    }

    fn observed_is_dark(&self) -> Option<bool> {
        match self.theme_mode.load(Ordering::Relaxed) {
            THEME_LIGHT => Some(false),
            THEME_DARK => Some(true),
            _ => None,
        }
    }

    fn is_dark_or_default(&self) -> bool {
        self.observed_is_dark().unwrap_or(false)
    }

    fn report_devtools_if_changed(&self, chart_id: &str, spec: &ChartSpec, is_dark: bool) {
        if !draki_runtime::chart_debug::is_chart_debug_active() {
            return;
        }
        let to_report = {
            let mut last = self
                .last_reported_snapshot
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if last
                .as_ref()
                .is_some_and(|snap| snapshot_matches_spec(snap, chart_id, spec, is_dark))
            {
                None
            } else {
                let snapshot = build_live_chart_snapshot(chart_id, spec, is_dark);
                if last.as_ref() != Some(&snapshot) {
                    *last = Some(snapshot.clone());
                    Some(snapshot)
                } else {
                    None
                }
            }
        };
        if let Some(snapshot) = to_report {
            draki_runtime::chart_debug::report_live_chart(snapshot);
        }
    }

    fn sync_theme_and_report_devtools(
        &self,
        debug_id: Option<&str>,
        spec: &ChartSpec,
        theme: &iced::Theme,
    ) -> bool {
        let is_dark = theme.extended_palette().is_dark;
        let encoded = if is_dark { THEME_DARK } else { THEME_LIGHT };
        self.theme_mode.store(encoded, Ordering::Relaxed);
        if let Some(id) = debug_id {
            self.report_devtools_if_changed(id, spec, is_dark);
        }
        is_dark
    }

    fn get_or_render_scene(
        &self,
        spec: &ChartSpec,
        cursor: Option<Point>,
        size: Size,
        is_dark: bool,
    ) -> (Arc<ChartScene>, ChartSceneCacheKey) {
        let layout = chart_layout_key(&self.inner, self.data_revision, size, spec, is_dark);
        let key = ChartSceneCacheKey {
            layout,
            hover_bits: cursor_bits(cursor),
        };
        {
            let cache = self.scene_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = cache.as_ref()
                && cached.key == key
            {
                return (Arc::clone(&cached.scene), key);
            }
        }
        let rendered = Arc::new(render_chart_scene_with_cursor(
            spec,
            &self.inner,
            cursor,
            size,
            is_dark,
        ));
        let mut cache = self.scene_cache.lock().unwrap_or_else(|e| e.into_inner());
        *cache = Some(CachedChartScene {
            key,
            scene: Arc::clone(&rendered),
        });
        (rendered, key)
    }

    fn resolve_scene_for_draw(
        &self,
        spec: &ChartSpec,
        cursor: Option<Point>,
        size: Size,
        is_dark: bool,
    ) -> (Arc<ChartScene>, bool) {
        let (scene, key) = self.get_or_render_scene(spec, cursor, size, is_dark);
        let mut drawn = self
            .last_drawn_key
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dirty = drawn.as_ref() != Some(&key);
        if dirty {
            *drawn = Some(key);
        }
        (scene, dirty)
    }
}

#[inline]
fn to_iced_color(c: ChartColor) -> iced::Color {
    iced::Color::from_rgba(c.r, c.g, c.b, c.a)
}

#[inline]
fn to_iced_point(p: Point) -> iced::Point {
    iced::Point::new(p.x, p.y)
}

#[inline]
fn to_iced_size(s: Size) -> iced::Size {
    iced::Size::new(s.width, s.height)
}

fn to_iced_path(cmds: &[PathCmd]) -> iced::widget::canvas::Path {
    iced::widget::canvas::Path::new(|b| {
        for cmd in cmds {
            match *cmd {
                PathCmd::MoveTo(p) => b.move_to(to_iced_point(p)),
                PathCmd::LineTo(p) => b.line_to(to_iced_point(p)),
                PathCmd::CubicTo { c1, c2, to } => {
                    b.bezier_curve_to(to_iced_point(c1), to_iced_point(c2), to_iced_point(to));
                }
                PathCmd::Close => b.close(),
            }
        }
    })
}

fn rounded_rect_path(rect: Rect, radius: f32) -> iced::widget::canvas::Path {
    let r = radius.min(rect.width * 0.5).min(rect.height * 0.5).max(0.0);
    if r <= 0.1 {
        return iced::widget::canvas::Path::rectangle(
            iced::Point::new(rect.x, rect.y),
            iced::Size::new(rect.width, rect.height),
        );
    }
    let x = rect.x;
    let y = rect.y;
    let w = rect.width;
    let h = rect.height;
    iced::widget::canvas::Path::new(|b| {
        b.move_to(iced::Point::new(x + r, y));
        b.line_to(iced::Point::new(x + w - r, y));
        b.bezier_curve_to(
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y + r),
        );
        b.line_to(iced::Point::new(x + w, y + h - r));
        b.bezier_curve_to(
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w - r, y + h),
        );
        b.line_to(iced::Point::new(x + r, y + h));
        b.bezier_curve_to(
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h - r),
        );
        b.line_to(iced::Point::new(x, y + r));
        b.bezier_curve_to(
            iced::Point::new(x, y),
            iced::Point::new(x, y),
            iced::Point::new(x + r, y),
        );
        b.close();
    })
}

fn to_iced_stroke<'a>(
    style: &StrokeStyle,
    dash_buf: &'a [f32; 2],
) -> iced::widget::canvas::Stroke<'a> {
    let mut s = iced::widget::canvas::Stroke::default()
        .with_color(to_iced_color(style.color))
        .with_width(style.width)
        .with_line_cap(if style.round_cap {
            iced::widget::canvas::LineCap::Round
        } else {
            iced::widget::canvas::LineCap::Butt
        })
        .with_line_join(if style.round_join {
            iced::widget::canvas::LineJoin::Round
        } else {
            iced::widget::canvas::LineJoin::Miter
        });
    if style.dash.is_some() {
        s.line_dash = iced::widget::canvas::LineDash {
            segments: dash_buf,
            offset: 0,
        };
    }
    s
}

/// Paints a slice of engine-agnostic [`DrawCommand`]s onto an Iced canvas [`iced::widget::canvas::Frame`].
pub fn paint_chart_scene(frame: &mut iced::widget::canvas::Frame, scene: &ChartScene) {
    let mut idx = 0usize;
    paint_commands(frame, &scene.commands, &mut idx);
}

fn paint_commands(
    frame: &mut iced::widget::canvas::Frame,
    commands: &[DrawCommand],
    idx: &mut usize,
) {
    while *idx < commands.len() {
        let cmd = &commands[*idx];
        *idx += 1;
        match cmd {
            DrawCommand::PushClip(rect) => {
                let region = iced::Rectangle::new(
                    iced::Point::new(rect.x, rect.y),
                    iced::Size::new(rect.width, rect.height),
                );
                frame.with_clip(region, |clipped| {
                    paint_commands(clipped, commands, idx);
                });
            }
            DrawCommand::PopClip => {
                return;
            }
            DrawCommand::FillPath {
                commands: pcmds,
                color,
            } => {
                frame.fill(&to_iced_path(pcmds), to_iced_color(*color));
            }
            DrawCommand::StrokePath {
                commands: pcmds,
                stroke,
            } => {
                let dash = stroke.dash.unwrap_or([0.0, 0.0]);
                frame.stroke(&to_iced_path(pcmds), to_iced_stroke(stroke, &dash));
            }
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                frame.fill(&rounded_rect_path(*rect, *radius), to_iced_color(*color));
            }
            DrawCommand::StrokeRect {
                rect,
                stroke,
                radius,
            } => {
                let dash = stroke.dash.unwrap_or([0.0, 0.0]);
                frame.stroke(
                    &rounded_rect_path(*rect, *radius),
                    to_iced_stroke(stroke, &dash),
                );
            }
            DrawCommand::FillCircle {
                center,
                radius,
                color,
            } => {
                let p = iced::widget::canvas::Path::circle(to_iced_point(*center), *radius);
                frame.fill(&p, to_iced_color(*color));
            }
            DrawCommand::StrokeCircle {
                center,
                radius,
                stroke,
            } => {
                let dash = stroke.dash.unwrap_or([0.0, 0.0]);
                let p = iced::widget::canvas::Path::circle(to_iced_point(*center), *radius);
                frame.stroke(&p, to_iced_stroke(stroke, &dash));
            }
            DrawCommand::Line { from, to, stroke } => {
                let dash = stroke.dash.unwrap_or([0.0, 0.0]);
                let p = iced::widget::canvas::Path::line(to_iced_point(*from), to_iced_point(*to));
                frame.stroke(&p, to_iced_stroke(stroke, &dash));
            }
            DrawCommand::Text(t) => {
                let align_x = match t.align_x {
                    TextAlignH::Left => iced::alignment::Horizontal::Left,
                    TextAlignH::Center => iced::alignment::Horizontal::Center,
                    TextAlignH::Right => iced::alignment::Horizontal::Right,
                };
                let align_y = match t.align_y {
                    TextAlignV::Top => iced::alignment::Vertical::Top,
                    TextAlignV::Center => iced::alignment::Vertical::Center,
                    TextAlignV::Bottom => iced::alignment::Vertical::Bottom,
                };
                let mut font = crate::DEFAULT_FONT;
                if t.bold {
                    font.weight = iced::font::Weight::Semibold;
                }
                frame.fill_text(iced::widget::canvas::Text {
                    content: t.content.clone(),
                    position: to_iced_point(t.position),
                    color: to_iced_color(t.color),
                    size: t.size.into(),
                    font,
                    align_x: align_x.into(),
                    align_y,
                    ..Default::default()
                });
            }
        }
    }
}

impl<Message> iced::widget::canvas::Program<Message> for DrakiChartProgram<Message> {
    type State = DrakiChartState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        let effective = effective_chart_spec_cow(&self.spec, self.debug_id.as_deref());
        let size = Size::new(bounds.width, bounds.height);

        match event {
            iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                if let Some(id) = self.debug_id.as_deref()
                    && let Some(is_dark) = state.observed_is_dark()
                {
                    state.report_devtools_if_changed(id, &effective, is_dark);
                }
                if state.tick(&effective, *now) {
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(
                iced::mouse::Event::CursorMoved { .. } | iced::mouse::Event::CursorLeft,
            ) => {
                let hover_interactive = effective.show_tooltip
                    || (effective.show_legend && effective.interactive_legend)
                    || self.on_point_click.is_some();
                if !hover_interactive && !(effective.zoomable && state.inner.is_panning) {
                    return None;
                }
                let rel = cursor.position_in(bounds).map(|p| Point::new(p.x, p.y));
                if state.inner.on_pointer_move(rel, size, &effective) {
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Left,
            )) => {
                let has_interactive_legend = effective.show_legend && effective.interactive_legend;
                let has_point_click = self.on_point_click.is_some();
                let zoom_click_active = effective.zoomable && state.inner.is_zoomed();
                if !has_interactive_legend && !zoom_click_active && !has_point_click {
                    return None;
                }
                let rel = cursor.position_in(bounds)?;
                let pt = Point::new(rel.x, rel.y);
                let now = iced::time::Instant::now();
                let click_count = match state.last_click_at {
                    Some(prev) if now.saturating_duration_since(prev) <= DOUBLE_CLICK_WINDOW => 2,
                    _ => 1,
                };
                state.last_click_at = Some(now);
                let hit_cursor = if has_point_click || effective.show_tooltip {
                    state.inner.cursor = Some(pt);
                    Some(pt)
                } else {
                    None
                };

                let (hit_scene, _) = state.get_or_render_scene(
                    &effective,
                    hit_cursor,
                    size,
                    state.is_dark_or_default(),
                );
                let outcome = state
                    .inner
                    .on_pointer_down(pt, &hit_scene, &effective, click_count);

                let chrome_handled = (outcome.needs_redraw && outcome.clicked_point.is_none())
                    || state.inner.is_panning;
                if let Some(clicked) = outcome.clicked_point
                    && let Some(handler) = self.on_point_click.as_ref()
                {
                    let msg = handler(clicked);
                    return Some(iced::widget::canvas::Action::publish(msg).and_capture());
                }
                if chrome_handled {
                    return Some(iced::widget::canvas::Action::request_redraw().and_capture());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )) => {
                if state.inner.on_pointer_up() {
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(iced::mouse::Event::WheelScrolled { delta })
                if effective.zoomable =>
            {
                let rel = cursor.position_in(bounds)?;
                let dy = match delta {
                    iced::mouse::ScrollDelta::Lines { y, .. } => *y,
                    iced::mouse::ScrollDelta::Pixels { y, .. } => *y / 24.0,
                };
                if state
                    .inner
                    .on_scroll(Point::new(rel.x, rel.y), dy, size, &effective)
                {
                    return Some(iced::widget::canvas::Action::request_redraw().and_capture());
                }
                None
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let effective = effective_chart_spec_cow(&self.spec, self.debug_id.as_deref());
        let is_dark =
            state.sync_theme_and_report_devtools(self.debug_id.as_deref(), &effective, theme);
        let size = Size::new(bounds.width, bounds.height);
        let live_cursor = cursor.position_in(bounds).map(|p| Point::new(p.x, p.y));
        let interactive = effective.show_tooltip
            || (effective.show_legend && effective.interactive_legend)
            || self.on_point_click.is_some();
        let effective_cursor = if interactive { live_cursor } else { None };

        let (scene, geometry_dirty) =
            state.resolve_scene_for_draw(&effective, effective_cursor, size, is_dark);
        if geometry_dirty {
            state.geometry_cache.clear();
        }
        let geom = state
            .geometry_cache
            .draw(renderer, to_iced_size(size), |frame| {
                paint_chart_scene(frame, &scene);
            });
        vec![geom]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        if state.inner.is_panning {
            return iced::mouse::Interaction::Grabbing;
        }
        let Some(rel) = cursor.position_in(bounds) else {
            return iced::mouse::Interaction::default();
        };
        let effective = effective_chart_spec_cow(&self.spec, self.debug_id.as_deref());
        let interactive = effective.show_tooltip
            || (effective.show_legend && effective.interactive_legend)
            || self.on_point_click.is_some();
        let pt = Point::new(rel.x, rel.y);
        let effective_cursor = if interactive { Some(pt) } else { None };
        let size = Size::new(bounds.width, bounds.height);
        let is_dark = state.is_dark_or_default();
        let layout = chart_layout_key(&state.inner, state.data_revision, size, &effective, is_dark);
        let want_hover_bits = cursor_bits(effective_cursor);

        let cached_for_layout = {
            let cache = state.scene_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache
                .as_ref()
                .filter(|c| c.key.layout == layout)
                .map(|c| (c.key.hover_bits, Arc::clone(&c.scene)))
        };

        let (scene, exact_cursor) = if let Some((cached_hover, scene)) = cached_for_layout {
            (scene, cached_hover == want_hover_bits)
        } else {
            let (fresh, _) = state.get_or_render_scene(&effective, effective_cursor, size, is_dark);
            (fresh, true)
        };

        let over_legend = effective.show_legend
            && effective.interactive_legend
            && scene.legend_hits.iter().any(|h| h.rect.contains(pt));
        let over_reset = scene.reset_zoom_rect.is_some_and(|r| r.contains(pt));
        if over_legend || over_reset {
            return iced::mouse::Interaction::Pointer;
        }

        if self.on_point_click.is_some() {
            let inside_plot = scene
                .plot_rect
                .is_none_or(|plot| plot_contains_with_margin(plot, pt, effective.kind));
            if inside_plot {
                let over_point = if exact_cursor {
                    scene.hovered_click.is_some()
                } else {
                    let (hover_scene, _) =
                        state.get_or_render_scene(&effective, Some(pt), size, is_dark);
                    hover_scene.hovered_click.is_some()
                };
                if over_point {
                    return iced::mouse::Interaction::Pointer;
                }
            }
        }

        if effective.zoomable && state.inner.is_zoomed() {
            return iced::mouse::Interaction::Grab;
        }
        iced::mouse::Interaction::default()
    }
}

#[inline]
fn canonical_f32_bits(v: f32) -> u32 {
    if v.is_nan() {
        0x7fc0_0000
    } else if v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

#[inline]
fn cursor_bits(cursor: Option<Point>) -> Option<(u32, u32)> {
    cursor.map(|p| (canonical_f32_bits(p.x), canonical_f32_bits(p.y)))
}

#[inline]
fn plot_contains_with_margin(plot: Rect, pt: Point, kind: ChartKind) -> bool {
    let margin = if kind == ChartKind::Scatter {
        36.0
    } else {
        12.0
    };
    pt.x >= plot.x - margin
        && pt.x <= plot.right() + margin
        && pt.y >= plot.y - margin
        && pt.y <= plot.bottom() + margin
}

#[inline]
fn mix_hash(hash: &mut u64, value: u64) {
    *hash ^= value;
    *hash = hash.wrapping_mul(0x100000001b3);
}

#[inline]
fn mix_f32(hash: &mut u64, value: f32) {
    mix_hash(hash, u64::from(canonical_f32_bits(value)));
}

#[inline]
fn mix_str(hash: &mut u64, s: &str) {
    mix_hash(hash, s.len() as u64);
    for &b in s.as_bytes() {
        mix_hash(hash, u64::from(b));
    }
}

#[inline]
fn mix_color(hash: &mut u64, c: ChartColor) {
    mix_f32(hash, c.r);
    mix_f32(hash, c.g);
    mix_f32(hash, c.b);
    mix_f32(hash, c.a);
}

fn mix_axis(hash: &mut u64, axis: &AxisSpec) {
    mix_hash(hash, u64::from(axis.show));
    mix_hash(hash, u64::from(axis.title.is_some()));
    if let Some(ref t) = axis.title {
        mix_str(hash, t);
    }
    mix_hash(hash, u64::from(axis.min.is_some()));
    if let Some(v) = axis.min {
        mix_f32(hash, v);
    }
    mix_hash(hash, u64::from(axis.max.is_some()));
    if let Some(v) = axis.max {
        mix_f32(hash, v);
    }
    mix_hash(hash, axis.scale as u64);
    mix_hash(hash, u64::from(axis.tick_count));
    mix_hash(hash, u64::from(axis.show_grid));
    mix_hash(hash, axis.format.notation as u64);
    mix_hash(hash, u64::from(axis.format.decimals.unwrap_or(255)));
    mix_str(hash, &axis.format.prefix);
    mix_str(hash, &axis.format.suffix);
}

fn hash_chart_spec(spec: &ChartSpec) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    mix_hash(&mut hash, spec.kind as u64);
    mix_hash(&mut hash, spec.labels.len() as u64);
    for lbl in &spec.labels {
        mix_str(&mut hash, lbl);
    }
    mix_hash(&mut hash, spec.series.len() as u64);
    for s in &spec.series {
        mix_str(&mut hash, &s.label);
        mix_hash(&mut hash, s.values.len() as u64);
        for &v in &s.values {
            mix_f32(&mut hash, v);
        }
        mix_hash(&mut hash, s.x_values.len() as u64);
        for &v in &s.x_values {
            mix_f32(&mut hash, v);
        }
        mix_hash(&mut hash, s.size_values.len() as u64);
        for &v in &s.size_values {
            mix_f32(&mut hash, v);
        }
        mix_color(&mut hash, s.color);
        mix_color(&mut hash, s.dark_color);
        mix_hash(&mut hash, s.kind as u64);
        mix_hash(&mut hash, s.y_axis as u64);
        mix_hash(&mut hash, u64::from(s.fill_area));
        mix_f32(&mut hash, s.stroke_width);
        mix_hash(&mut hash, u64::from(s.dashed));
        mix_hash(&mut hash, u64::from(s.show_points));
        mix_f32(&mut hash, s.point_radius);
        mix_hash(&mut hash, s.curve.map_or(255, |c| c as u64));
    }
    let flags: u64 = u64::from(spec.smooth)
        | (u64::from(spec.horizontal) << 1)
        | (u64::from(spec.show_grid) << 2)
        | (u64::from(spec.show_axes) << 3)
        | (u64::from(spec.show_legend) << 4)
        | (u64::from(spec.interactive_legend) << 5)
        | (u64::from(spec.show_tooltip) << 6)
        | (u64::from(spec.show_values) << 7)
        | (u64::from(spec.connect_nulls) << 8)
        | (u64::from(spec.animate) << 9)
        | (u64::from(spec.zoomable) << 10);
    mix_hash(&mut hash, flags);
    mix_hash(&mut hash, spec.curve as u64);
    mix_hash(&mut hash, spec.stacking as u64);
    mix_hash(&mut hash, spec.legend_position as u64);
    mix_f32(&mut hash, spec.donut_ratio);
    mix_f32(&mut hash, spec.bar_radius);
    mix_f32(&mut hash, spec.start_angle_deg);
    mix_f32(&mut hash, spec.end_angle_deg);
    mix_axis(&mut hash, &spec.x_axis);
    mix_axis(&mut hash, &spec.y_axis);
    mix_hash(&mut hash, u64::from(spec.y_axis_right.is_some()));
    if let Some(ref right) = spec.y_axis_right {
        mix_axis(&mut hash, right);
    }
    mix_hash(&mut hash, spec.reference_lines.len() as u64);
    for rl in &spec.reference_lines {
        mix_f32(&mut hash, rl.value);
        mix_hash(&mut hash, rl.axis as u64);
        mix_hash(&mut hash, u64::from(rl.dashed));
        mix_color(&mut hash, rl.color);
        mix_color(&mut hash, rl.dark_color);
        if let Some(ref lbl) = rl.label {
            mix_str(&mut hash, lbl);
        }
    }
    mix_hash(&mut hash, spec.reference_bands.len() as u64);
    for rb in &spec.reference_bands {
        mix_f32(&mut hash, rb.from);
        mix_f32(&mut hash, rb.to);
        mix_hash(&mut hash, rb.axis as u64);
        mix_color(&mut hash, rb.color);
        mix_color(&mut hash, rb.dark_color);
        if let Some(ref lbl) = rb.label {
            mix_str(&mut hash, lbl);
        }
    }
    if let Some(ref empty) = spec.empty_text {
        mix_str(&mut hash, empty);
    }
    hash
}

fn hash_hidden_series(hidden: &[bool]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    mix_hash(&mut hash, hidden.len() as u64);
    for (idx, &is_hidden) in hidden.iter().enumerate() {
        if is_hidden {
            mix_hash(&mut hash, idx as u64 + 1);
        }
    }
    hash
}

fn chart_layout_key(
    state: &ChartState,
    data_revision: u64,
    size: Size,
    spec: &ChartSpec,
    is_dark: bool,
) -> ChartLayoutKey {
    ChartLayoutKey {
        spec_hash: hash_chart_spec(spec),
        size_bits: (
            canonical_f32_bits(size.width),
            canonical_f32_bits(size.height),
        ),
        is_dark,
        progress_bits: canonical_f32_bits(state.entrance_progress(spec.animate)),
        data_anim_bits: canonical_f32_bits(state.data_progress(spec.animate)),
        data_revision,
        zoom_bits: (
            canonical_f32_bits(state.zoom_start),
            canonical_f32_bits(state.zoom_end),
        ),
        hidden_series_hash: hash_hidden_series(&state.hidden_series),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    fn sample_spec() -> ChartSpec {
        ChartSpec {
            kind: ChartKind::Line,
            labels: vec!["Mon".into(), "Tue".into(), "Wed".into()],
            series: vec![
                ChartSeries {
                    label: "Revenue".into(),
                    values: vec![10.0, 20.0, 30.0],
                    color: ChartColor::from_rgb8(56, 189, 248),
                    dark_color: ChartColor::from_rgb8(125, 211, 252),
                    ..ChartSeries::default()
                },
                ChartSeries {
                    label: "Empty".into(),
                    values: vec![],
                    color: ChartColor::from_rgba8(244, 63, 94, 0.5),
                    dark_color: ChartColor::from_rgba8(251, 113, 133, 0.5),
                    fill_area: true,
                    stroke_width: 1.5,
                    ..ChartSeries::default()
                },
            ],
            show_legend: true,
            zoomable: true,
            ..ChartSpec::default()
        }
    }

    #[test]
    fn iced_chart_program_handles_anim_debug_devtools_legend_zoom_and_point_clicks() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let captured: Rc<RefCell<Vec<ChartClickEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let captured_cb = Rc::clone(&captured);

        let t0 = iced::time::Instant::now();
        let prog = DrakiChartProgram::new(sample_spec())
            .with_debug_id("page:Dash#3")
            .on_point_click(move |ev| {
                captured_cb.borrow_mut().push(ev.clone());
                ev.label
            });
        let mut state = DrakiChartState::default();
        let bounds = iced::Rectangle::with_size(iced::Size::new(320.0, 200.0));

        // Frame-0 RedrawRequested before first draw() animates without publishing a premature
        // light-mode snapshot; once draw() observes an authoritative Theme, live stats are reported.
        let ev = iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(t0));
        let act = iced::widget::canvas::Program::update(
            &prog,
            &mut state,
            &ev,
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert!(act.is_some());
        assert!(draki_runtime::chart_debug::live_charts().is_empty());

        let effective = effective_chart_spec_cow(&prog.spec, prog.debug_id.as_deref());
        // Dormant fast-path: while chart debug is inactive, zero snapshots are allocated/reported.
        assert!(!draki_runtime::chart_debug::is_chart_debug_active());
        assert!(!state.sync_theme_and_report_devtools(
            prog.debug_id.as_deref(),
            &effective,
            &iced::Theme::Light,
        ));
        assert!(draki_runtime::chart_debug::live_charts().is_empty());

        draki_runtime::chart_debug::set_chart_debug_active(true);
        assert!(!state.sync_theme_and_report_devtools(
            prog.debug_id.as_deref(),
            &effective,
            &iced::Theme::Light,
        ));
        let live = draki_runtime::chart_debug::live_charts();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].chart_id, "page:Dash#3");
        assert_eq!(live[0].series.len(), 2);
        assert_eq!(live[0].series[0].sum, 60.0);
        assert_eq!(live[0].series[1].label, "Empty");
        assert_eq!(
            (
                live[0].series[1].min,
                live[0].series[1].max,
                live[0].series[1].sum
            ),
            (0.0, 0.0, 0.0)
        );

        // Pausing via anim_debug halts redraw requests; resuming & completing stops redraws.
        draki_runtime::anim_debug::set_anim_paused(true);
        let paused_ev = iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(
            t0 + Duration::from_millis(200),
        ));
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &paused_ev,
                bounds,
                iced::mouse::Cursor::Unavailable,
            )
            .is_none()
        );
        draki_runtime::anim_debug::set_anim_paused(false);

        let ev_resume = iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(
            t0 + Duration::from_millis(250),
        ));
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &ev_resume,
                bounds,
                iced::mouse::Cursor::Unavailable,
            )
            .is_some()
        );
        let ev_done = iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(
            t0 + Duration::from_millis(1000),
        ));
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &ev_done,
                bounds,
                iced::mouse::Cursor::Unavailable,
            )
            .is_none(),
            "completed entrance must stop requesting redraws"
        );
        assert!((state.inner.entrance_progress(true) - 1.0).abs() < 1e-4);

        // Clicking outside bounds returns None and does not invoke callback.
        let click_ev = iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
            iced::mouse::Button::Left,
        ));
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &click_ev,
                bounds,
                iced::mouse::Cursor::Available(iced::Point::new(500.0, 500.0)),
            )
            .is_none()
        );
        assert!(captured.borrow().is_empty());

        // Clicking legend toggles visibility WITHOUT firing on_point_click.
        let base_scene =
            render_chart_scene(&prog.spec, &state.inner, Size::new(320.0, 200.0), false);
        let legend_pt = iced::Point::new(
            base_scene.legend_hits[0].rect.x + 5.0,
            base_scene.legend_hits[0].rect.y + 5.0,
        );
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &click_ev,
                bounds,
                iced::mouse::Cursor::Available(legend_pt),
            )
            .is_some()
        );
        assert!(state.inner.is_series_hidden(0));
        assert!(captured.borrow().is_empty());
        // Toggle back visible.
        let _ = iced::widget::canvas::Program::update(
            &prog,
            &mut state,
            &click_ev,
            bounds,
            iced::mouse::Cursor::Available(legend_pt),
        );
        assert!(!state.inner.is_series_hidden(0));

        // Clicking center of plot fires on_point_click with exact middle datum ("Tue", 20.0).
        let plot = base_scene.plot_rect.expect("plot rect");
        let center_pt = iced::Point::new(plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &click_ev,
                bounds,
                iced::mouse::Cursor::Available(center_pt),
            )
            .is_some()
        );
        {
            let events = captured.borrow();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].series_index, 0);
            assert_eq!(events[0].point_index, 1);
            assert_eq!(events[0].label, "Tue");
            assert_eq!(events[0].value, 20.0);
        }

        // Scroll zoom narrows zoom window and sets Grab cursor interaction.
        let wheel_ev = iced::widget::canvas::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        });
        assert!(
            iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &wheel_ev,
                bounds,
                iced::mouse::Cursor::Available(center_pt),
            )
            .is_some()
        );
        assert!(state.inner.is_zoomed());
    }

    #[test]
    fn devtools_snapshot_tracks_iced_theme_dark_mode_dedup_overrides_and_no_debug_id() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        draki_runtime::chart_debug::set_chart_debug_active(true);

        let bounds = iced::Rectangle::with_size(iced::Size::new(320.0, 200.0));
        let redraw_ev = || {
            iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))
        };

        // A chart without debug_id must never emit live DevTools snapshots.
        let unlabelled = DrakiChartProgram::<()>::new(sample_spec());
        let mut unlabelled_state = DrakiChartState::default();
        assert!(unlabelled_state.sync_theme_and_report_devtools(
            unlabelled.debug_id.as_deref(),
            &unlabelled.spec,
            &iced::Theme::Dark,
        ));
        let _ = iced::widget::canvas::Program::update(
            &unlabelled,
            &mut unlabelled_state,
            &redraw_ev(),
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert!(draki_runtime::chart_debug::live_charts().is_empty());

        let prog = DrakiChartProgram::<()>::new(sample_spec()).with_debug_id("page:ThemeChart#1");
        let mut state = DrakiChartState::default();
        let effective = effective_chart_spec_cow(&prog.spec, prog.debug_id.as_deref());

        // Frame-0 RedrawRequested before draw() observes a Theme must not publish a bogus light snapshot.
        let _ = iced::widget::canvas::Program::update(
            &prog,
            &mut state,
            &redraw_ev(),
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert!(draki_runtime::chart_debug::live_charts().is_empty());

        // Dark Iced theme derives is_dark = true and reports dark series color (#7dd3fc).
        assert!(state.sync_theme_and_report_devtools(
            prog.debug_id.as_deref(),
            &effective,
            &iced::Theme::Dark,
        ));
        let dark_live = draki_runtime::chart_debug::live_charts();
        assert_eq!(dark_live.len(), 1);
        assert_eq!(dark_live[0].chart_id, "page:ThemeChart#1");
        assert_eq!(dark_live[0].series[0].color, "#7dd3fc");
        assert!(dark_live[0].show_grid);

        // Snapshot deduplication: if externally removed and spec/theme are unchanged,
        // RedrawRequested must not spuriously re-emit.
        assert!(draki_runtime::chart_debug::remove_live_chart(
            "page:ThemeChart#1"
        ));
        let _ = iced::widget::canvas::Program::update(
            &prog,
            &mut state,
            &redraw_ev(),
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert!(draki_runtime::chart_debug::live_charts().is_empty());

        // Applying a DevTools override mutates the effective spec, causing RedrawRequested
        // to re-emit while preserving dark mode (#7dd3fc).
        draki_runtime::chart_debug::set_chart_override(
            "page:ThemeChart#1".to_string(),
            draki_runtime::chart_debug::ChartOverride {
                show_grid: Some(false),
                ..Default::default()
            },
        );
        let _ = iced::widget::canvas::Program::update(
            &prog,
            &mut state,
            &redraw_ev(),
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        let overridden = draki_runtime::chart_debug::live_charts();
        assert_eq!(overridden.len(), 1);
        assert!(!overridden[0].show_grid);
        assert_eq!(overridden[0].series[0].color, "#7dd3fc");

        // Switching to Iced Light theme updates DevTools snapshot to light series color (#38bdf8).
        let effective_with_override =
            effective_chart_spec_cow(&prog.spec, prog.debug_id.as_deref());
        assert!(!state.sync_theme_and_report_devtools(
            prog.debug_id.as_deref(),
            &effective_with_override,
            &iced::Theme::Light,
        ));
        let light_live = draki_runtime::chart_debug::live_charts();
        assert_eq!(light_live.len(), 1);
        assert!(!light_live[0].show_grid);
        assert_eq!(light_live[0].series[0].color, "#38bdf8");
    }

    #[test]
    fn scene_cache_reuses_scene_and_services_mouse_interaction_without_empty_space_rerenders() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let mut spec = sample_spec();
        spec.animate = false;
        let prog = DrakiChartProgram::new(spec.clone()).on_point_click(|ev| ev.point_index);
        let mut state = DrakiChartState::default();
        state.inner.sync_spec(&spec);

        let bounds = iced::Rectangle::with_size(iced::Size::new(360.0, 220.0));
        let size = Size::new(bounds.width, bounds.height);

        let cached_scene = |st: &DrakiChartState| -> Arc<ChartScene> {
            Arc::clone(
                &st.scene_cache
                    .lock()
                    .expect("iced chart scene cache poisoned")
                    .as_ref()
                    .expect("scene cache populated")
                    .scene,
            )
        };

        // First draw populates both the scene cache and drawn key (dirty = true).
        let (scene1, dirty1) = state.resolve_scene_for_draw(&spec, None, size, false);
        assert!(dirty1);
        assert!(Arc::ptr_eq(&scene1, &cached_scene(&state)));

        // Second identical draw hits the cache cleanly with geometry_dirty == false.
        let (scene2, dirty2) = state.resolve_scene_for_draw(&spec, None, size, false);
        assert!(!dirty2);
        assert!(Arc::ptr_eq(&scene1, &scene2));

        // Moving cursor over legend hits returns Pointer from cached scene without replacing it.
        let legend_rect = scene1.legend_hits[0].rect;
        let legend_pt = iced::Point::new(legend_rect.x + 4.0, legend_rect.y + 4.0);
        let legend_interaction = iced::widget::canvas::Program::mouse_interaction(
            &prog,
            &state,
            bounds,
            iced::mouse::Cursor::Available(legend_pt),
        );
        assert_eq!(legend_interaction, iced::mouse::Interaction::Pointer);
        assert!(Arc::ptr_eq(&scene1, &cached_scene(&state)));

        // Moving cursor pixel-by-pixel across empty space outside plot_rect (top-left margin)
        // must NOT trigger any full `render_chart_scene` calls!
        for x in 1..=6 {
            let empty_pt = iced::Point::new(x as f32, bounds.height - 2.0);
            let interaction = iced::widget::canvas::Program::mouse_interaction(
                &prog,
                &state,
                bounds,
                iced::mouse::Cursor::Available(empty_pt),
            );
            assert_eq!(interaction, iced::mouse::Interaction::default());
        }
        assert!(
            Arc::ptr_eq(&scene1, &cached_scene(&state)),
            "empty-space cursor moves must not re-render chart scenes"
        );

        // Hovering inside plot_rect with on_point_click resolves Pointer and caches that scene
        // so an immediate draw/click at the same point reuses it without re-rendering.
        let plot = scene1.plot_rect.expect("plot rect");
        let center_pt = iced::Point::new(plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
        let plot_interaction = iced::widget::canvas::Program::mouse_interaction(
            &prog,
            &state,
            bounds,
            iced::mouse::Cursor::Available(center_pt),
        );
        assert_eq!(plot_interaction, iced::mouse::Interaction::Pointer);
        let hovered_cached = cached_scene(&state);
        assert!(!Arc::ptr_eq(&scene1, &hovered_cached));

        let (scene3, dirty3) = state.resolve_scene_for_draw(
            &spec,
            Some(Point::new(center_pt.x, center_pt.y)),
            size,
            false,
        );
        assert!(
            dirty3,
            "cursor moved into plot, so GPU geometry must refresh"
        );
        assert!(scene3.hovered_click.is_some());
        assert!(
            Arc::ptr_eq(&hovered_cached, &scene3),
            "draw must reuse the scene already rendered by mouse_interaction"
        );

        // Theme switch invalidates the cache and triggers a fresh render.
        let (dark_scene, dirty_dark) = state.resolve_scene_for_draw(&spec, None, size, true);
        assert!(dirty_dark);
        assert!(!Arc::ptr_eq(&scene3, &dark_scene));
    }

    #[test]
    fn non_interactive_iced_chart_preserves_scene_and_geometry_cache_across_hover_moves() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let default_font = if cfg!(target_os = "windows") {
            iced::Font::with_name("Segoe UI")
        } else {
            iced::Font::DEFAULT
        };
        let renderer = iced::futures::executor::block_on(
            <iced::Renderer as iced::advanced::renderer::Headless>::new(
                default_font,
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ),
        )
        .expect("headless tiny-skia renderer");

        let mut spec = sample_spec();
        spec.animate = false;
        spec.show_tooltip = false;
        spec.show_legend = false;
        // Keep default `spec.interactive_legend == true` to ensure hidden legends never mark
        // a non-interactive `<LineChart tooltip={false} legend={false} />` as interactive.

        let prog = DrakiChartProgram::<()>::new(spec.clone());
        let mut state = DrakiChartState::default();
        state.inner.sync_spec(&spec);
        let bounds = iced::Rectangle::with_size(iced::Size::new(360.0, 220.0));

        // Initial draw without cursor populates scene_cache with hover_bits == None
        // and emits non-empty cached canvas geometry.
        let initial_geoms = iced::widget::canvas::Program::draw(
            &prog,
            &state,
            &renderer,
            &iced::Theme::Light,
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert_eq!(initial_geoms.len(), 1);
        let initial_geom_dbg = format!("{:?}", initial_geoms[0]);

        let (initial_key, initial_scene) = {
            let guard = state.scene_cache.lock().expect("scene_cache lock");
            let cached = guard.as_ref().expect("cached scene");
            (cached.key, Arc::clone(&cached.scene))
        };
        assert_eq!(initial_key.hover_bits, None);

        // Seed `geometry_cache` with an empty sentinel of identical bounds so any spurious
        // `state.geometry_cache.clear()` inside `Program::draw` would repaint and fail.
        state.geometry_cache.clear();
        let sentinel_geom = state
            .geometry_cache
            .draw(&renderer, bounds.size(), |_frame| {});
        let sentinel_dbg = format!("{sentinel_geom:?}");
        assert_ne!(
            initial_geom_dbg, sentinel_dbg,
            "initial chart draw must populate non-empty canvas primitives"
        );

        let plot = initial_scene.plot_rect.expect("plot rect");
        let probe_points = [
            (2.0, 2.0),
            (plot.x + plot.width * 0.5, plot.y + plot.height * 0.5),
            (plot.right() - 6.0, plot.bottom() - 6.0),
        ];

        for (x, y) in probe_points {
            let cursor = iced::mouse::Cursor::Available(iced::Point::new(x, y));
            let move_action = iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &iced::widget::canvas::Event::Mouse(iced::mouse::Event::CursorMoved {
                    position: iced::Point::new(x, y),
                }),
                bounds,
                cursor,
            );
            assert!(move_action.is_none());
            let press_action = iced::widget::canvas::Program::update(
                &prog,
                &mut state,
                &iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
                    iced::mouse::Button::Left,
                )),
                bounds,
                cursor,
            );
            assert!(
                press_action.is_none(),
                "non-interactive chart click must not be captured so parent MouseArea fires"
            );
            let interaction =
                iced::widget::canvas::Program::mouse_interaction(&prog, &state, bounds, cursor);
            assert_eq!(interaction, iced::mouse::Interaction::default());
            let hover_geoms = iced::widget::canvas::Program::draw(
                &prog,
                &state,
                &renderer,
                &iced::Theme::Light,
                bounds,
                cursor,
            );
            assert_eq!(hover_geoms.len(), 1);
            assert_eq!(
                format!("{:?}", hover_geoms[0]),
                sentinel_dbg,
                "non-interactive draw must preserve geometry_cache without clearing or repainting"
            );
            let guard = state.scene_cache.lock().expect("scene_cache lock");
            let cached = guard.as_ref().expect("cached scene");
            assert_eq!(cached.key.hover_bits, None);
            assert!(
                Arc::ptr_eq(&initial_scene, &cached.scene),
                "non-interactive chart must not invalidate scene_cache on hover or click"
            );
            let drawn_key = *state.last_drawn_key.lock().expect("last_drawn_key lock");
            assert_eq!(drawn_key, Some(initial_key));
        }

        // Actual theme invalidation must mark geometry dirty, clear geometry_cache, and repaint.
        let dark_geoms = iced::widget::canvas::Program::draw(
            &prog,
            &state,
            &renderer,
            &iced::Theme::Dark,
            bounds,
            iced::mouse::Cursor::Unavailable,
        );
        assert_eq!(dark_geoms.len(), 1);
        assert_ne!(
            format!("{:?}", dark_geoms[0]),
            sentinel_dbg,
            "theme switch must clear geometry_cache and repaint chart primitives"
        );

        // With interactive legend visible and on_point_click == None, plot-body clicks must bubble
        // uncaptured BOTH when show_tooltip is false AND when show_tooltip is true (where
        // hovered_click is Some and outcome.needs_redraw is true), while legend clicks capture.
        for show_tooltip in [false, true] {
            let mut legend_spec = sample_spec();
            legend_spec.animate = false;
            legend_spec.show_tooltip = show_tooltip;
            legend_spec.show_legend = true;
            legend_spec.interactive_legend = true;
            let legend_prog = DrakiChartProgram::<()>::new(legend_spec.clone());
            let mut legend_state = DrakiChartState::default();
            legend_state.inner.sync_spec(&legend_spec);
            let (legend_scene, _) = legend_state.resolve_scene_for_draw(
                &legend_spec,
                None,
                Size::new(bounds.width, bounds.height),
                false,
            );
            let legend_plot = legend_scene.plot_rect.expect("plot rect");
            let plot_center = iced::Point::new(
                legend_plot.x + legend_plot.width * 0.5,
                legend_plot.y + legend_plot.height * 0.5,
            );
            let plot_press = iced::widget::canvas::Program::update(
                &legend_prog,
                &mut legend_state,
                &iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
                    iced::mouse::Button::Left,
                )),
                bounds,
                iced::mouse::Cursor::Available(plot_center),
            );
            assert!(
                plot_press.is_none(),
                "plot-body click without on_point_click must not be captured (show_tooltip={show_tooltip})"
            );

            let legend_hit = legend_scene.legend_hits[0].rect;
            let legend_pt = iced::Point::new(legend_hit.x + 4.0, legend_hit.y + 4.0);
            let legend_press = iced::widget::canvas::Program::update(
                &legend_prog,
                &mut legend_state,
                &iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
                    iced::mouse::Button::Left,
                )),
                bounds,
                iced::mouse::Cursor::Available(legend_pt),
            );
            let (published_msg, redraw_req, event_status) = legend_press
                .expect("interactive legend click must return an action")
                .into_inner();
            assert_eq!(published_msg, None);
            assert_eq!(redraw_req, iced::window::RedrawRequest::NextFrame);
            assert_eq!(
                event_status,
                iced::event::Status::Captured,
                "interactive legend click must capture event so parent MouseArea does not fire"
            );
            assert!(legend_state.inner.is_series_hidden(0));
        }
    }
}
