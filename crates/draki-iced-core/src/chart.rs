//! Thin Iced 0.14 GPU Canvas adapter powered by the engine-agnostic [`draki_chart`] kernel.

use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

pub use draki_chart::{
    AxisScale, AxisSide, AxisSpec, ChartClickEvent, ChartColor, ChartKind, ChartScene, ChartSeries,
    ChartSpec, ChartState, CurveMode, DrawCommand, LegendPosition, NumericScale, PathCmd, Point,
    Rect, RefAxis, ReferenceBand, ReferenceLine, SeriesKind, Size, StackingMode, StrokeStyle,
    TextAlignH, TextAlignV, ValueFormat, ValueNotation, apply_chart_override,
    build_live_chart_snapshot, default_dark_palette, default_light_palette, effective_chart_spec,
    effective_chart_spec_cow, render_chart_scene, scene_to_svg,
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

/// Persistent Iced canvas state wrapping the engine-agnostic [`ChartState`].
#[derive(Debug, Debug, Clone)]
struct ChartHitCache {
    region_key: u64,
    cursor: Option<(u32, u32)>,
    legend_hits: Vec<LegendHitItem>,
    reset_zoom_rect: Option<Rect>,
    hovered_click: Option<ChartClickEvent>,
}

#[derive(Debug)]
pub struct DrakiChartState {
    pub inner: ChartState,
    last_tick: Option<iced::time::Instant>,
    last_click_at: Option<iced::time::Instant>,
    theme_mode: AtomicU8,
    last_reported_snapshot: Mutex<Option<draki_runtime::chart_debug::LiveChartSnapshot>>,
    hit_cache: Mutex<Option<ChartHitCache>>,
}

impl Default for DrakiChartState {
    fn default() -> Self {
        Self {
            inner: ChartState::default(),
            last_tick: None,
            last_click_at: None,
            theme_mode: AtomicU8::new(THEME_UNOBSERVED),
            last_reported_snapshot: Mutex::new(None),
            hit_cache: Mutex::new(None),
        }
    }
}

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(320);

impl DrakiChartState {
    fn tick(&mut self, spec: &ChartSpec, now: iced::time::Instant) -> bool {
        let data_changed = self.inner.sync_spec(spec);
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
        let snapshot = build_live_chart_snapshot(chart_id, spec, is_dark);
        let changed = {
            let mut last = self
                .last_reported_snapshot
                .lock()
                .expect("chart devtools snapshot mutex poisoned");
            if last.as_ref() != Some(&snapshot) {
                *last = Some(snapshot.clone());
                true
            } else {
                false
            }
        };
        if changed {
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
                let mut font = iced::Font::DEFAULT;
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
                let rel = cursor.position_in(bounds).map(|p| Point::new(p.x, p.y));
                if state.inner.on_pointer_move(rel, size, &effective) {
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Left,
            )) => {
                let rel = cursor.position_in(bounds)?;
                let pt = Point::new(rel.x, rel.y);
                let now = iced::time::Instant::now();
                let click_count = match state.last_click_at {
                    Some(prev) if now.saturating_duration_since(prev) <= DOUBLE_CLICK_WINDOW => 2,
                    _ => 1,
                };
                state.last_click_at = Some(now);
                state.inner.cursor = Some(pt);

                let hit_scene =
                    render_chart_scene(&effective, &state.inner, size, state.is_dark_or_default());
                let outcome = state
                    .inner
                    .on_pointer_down(pt, &hit_scene, &effective, click_count);

                if let Some(clicked) = outcome.clicked_point
                    && let Some(handler) = self.on_point_click.as_ref()
                {
                    let msg = handler(clicked);
                    return Some(iced::widget::canvas::Action::publish(msg).and_capture());
                }
                if outcome.needs_redraw {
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

        // Ensure cursor matches live draw coordinates even on initial hover before move settles.
        let mut draw_state = state.inner.clone();
        draw_state.cursor = cursor.position_in(bounds).map(|p| Point::new(p.x, p.y));

        let scene = render_chart_scene(&effective, &draw_state, size, is_dark);
        let mut frame = iced::widget::canvas::Frame::new(renderer, to_iced_size(size));
        paint_chart_scene(&mut frame, &scene);
        vec![frame.into_geometry()]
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
        let pt = Point::new(rel.x, rel.y);
        let size = Size::new(bounds.width, bounds.height);
        let is_dark = state.is_dark_or_default();
        let cursor_bits = Some((pt.x.to_bits(), pt.y.to_bits()));
        let region_key = chart_hit_region_key(&state.inner, size, &effective, is_dark);
        let hits = {
            let mut cache = state
                .hit_cache
                .lock()
                .expect("iced chart hit cache poisoned");
            let reusable = cache
                .as_ref()
                .is_some_and(|hit| hit.region_key == region_key);
            if reusable && cache.as_ref().is_some_and(|hit| hit.cursor == cursor_bits) {
                cache.clone()
            } else if reusable && self.on_point_click.is_none() {
                cache.clone()
            } else {
                let mut hover = state.inner.clone();
                hover.cursor = Some(pt);
                let scene = render_chart_scene(&effective, &hover, size, is_dark);
                let fresh = ChartHitCache {
                    region_key,
                    cursor: cursor_bits,
                    legend_hits: scene.legend_hits,
                    reset_zoom_rect: scene.reset_zoom_rect,
                    hovered_click: scene.hovered_click,
                };
                *cache = Some(fresh.clone());
                Some(fresh)
            }
        };
        if let Some(hit) = hits {
            let over_legend = effective.show_legend
                && effective.interactive_legend
                && hit.legend_hits.iter().any(|h| h.rect.contains(pt));
            let over_reset = hit.reset_zoom_rect.is_some_and(|r| r.contains(pt));
            let over_point = self.on_point_click.is_some() && hit.hovered_click.is_some();
            if over_legend || over_reset || over_point {
                return iced::mouse::Interaction::Pointer;
            }
        }
        if effective.zoomable && state.inner.is_zoomed() {
            return iced::mouse::Interaction::Grab;
        }
        iced::mouse::Interaction::default()
    }
}

fn mix_hash(hash: &mut u64, value: u64) {
    *hash = hash.wrapping_mul(0x100000001b3).wrapping_add(value);
}

fn chart_hit_region_key(state: &ChartState, size: Size, spec: &ChartSpec, is_dark: bool) -> u64 {
    let mut hash = 0xcbf29ce484222325;
    mix_hash(&mut hash, size.width.to_bits() as u64);
    mix_hash(&mut hash, size.height.to_bits() as u64);
    mix_hash(&mut hash, u64::from(is_dark));
    mix_hash(&mut hash, state.elapsed.to_bits() as u64);
    mix_hash(&mut hash, state.zoom_start.to_bits() as u64);
    mix_hash(&mut hash, state.zoom_end.to_bits() as u64);
    mix_hash(&mut hash, state.last_replay_epoch);
    mix_hash(&mut hash, state.hidden_series.len() as u64);
    for (idx, hidden) in state.hidden_series.iter().enumerate() {
        if *hidden {
            mix_hash(&mut hash, idx as u64 + 1);
        }
    }
    mix_hash(&mut hash, spec.labels.len() as u64);
    mix_hash(&mut hash, spec.series.len() as u64);
    mix_hash(&mut hash, u64::from(spec.show_legend));
    mix_hash(&mut hash, u64::from(spec.interactive_legend));
    mix_hash(&mut hash, u64::from(spec.zoomable));
    mix_hash(&mut hash, u64::from(spec.show_tooltip));
    mix_hash(&mut hash, spec.kind.as_str().len() as u64);
    for series in &spec.series {
        mix_hash(&mut hash, series.values.len() as u64);
    }
    hash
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
}
