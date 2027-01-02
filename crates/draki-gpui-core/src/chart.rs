//! Thin GPUI 0.3 [`gpui::Element`] adapter powered by the engine-agnostic [`draki_chart`] kernel.
//!
//! Persists per-element [`ChartState`] inside GPUI's native element state tree
//! (`window.with_element_state`), drives smooth VSync animations via
//! `window.request_animation_frame()`, supports interactive legend toggling, hover tooltips,
//! scroll-wheel zoom / drag pan, and click callbacks with zero boilerplate on the root `App`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use web_time::Instant;

pub use draki_chart::{
    AxisScale, AxisSide, AxisSpec, ChartClickEvent, ChartColor, ChartKind, ChartScene, ChartSeries,
    ChartSpec, ChartState, CurveMode, DrawCommand, LegendPosition, NumericScale, PathCmd, Point,
    Rect, RefAxis, ReferenceBand, ReferenceLine, SeriesKind, Size, StackingMode, StrokeStyle,
    TextAlignH, TextAlignV, ValueFormat, ValueNotation, apply_chart_override,
    build_live_chart_snapshot, default_dark_palette, default_light_palette, effective_chart_spec,
    effective_chart_spec_cow, render_chart_scene, scene_to_svg,
};
use gpui::{
    AnyElement, App, BorderStyle, Bounds, ContentMask, Corners, DispatchPhase, Edges, Element,
    ElementId, FillOptions, Font, FontWeight, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, LineCap, LineJoin, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, PathStyle, Pixels, Rgba, ScrollDelta, ScrollEvent, ShapedLine,
    SharedString, StrokeOptions, Styled as _, TextAlign, TextRun, Window, div, point, px, quad,
    size,
};

/// Callback invoked when the user clicks a point, bar, or slice inside a GPUI [`DrakiChart`].
pub type ChartClickCallback = Box<dyn Fn(ChartClickEvent, &mut Window, &mut App)>;

/// Maximum number of shaped axis/legend/tooltip text runs cached per chart element.
const SHAPED_TEXT_CACHE_CAPACITY: usize = 128;

const FNV1A_64_OFFSET: u64 = 0xcbf29ce484222325;
const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_64_OFFSET;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

#[derive(Clone, PartialEq, Eq)]
struct ShapedTextStyleKey {
    base_font: Font,
    bold: bool,
    size_bits: u32,
    color_bits: [u32; 4],
    content_hash: u64,
    content_len: usize,
}

struct ShapedTextCacheEntry {
    style_key: ShapedTextStyleKey,
    /// Present only when the raw label contained `'\n'` before single-line normalization.
    raw_multiline: Option<Box<str>>,
    normalized_text: SharedString,
    shaped: Rc<ShapedLine>,
}

impl ShapedTextCacheEntry {
    #[inline]
    fn matches(&self, style_key: &ShapedTextStyleKey, raw_content: &str) -> bool {
        if &self.style_key != style_key {
            return false;
        }
        match &self.raw_multiline {
            Some(raw) => raw.as_ref() == raw_content,
            None => self.normalized_text.as_ref() == raw_content,
        }
    }
}

#[derive(Default)]
struct ShapedTextRunCache {
    entries: VecDeque<ShapedTextCacheEntry>,
}

impl ShapedTextRunCache {
    fn get_or_shape<F>(
        &mut self,
        base_font: &Font,
        text_cmd: &draki_chart::TextCmd,
        shape_fn: &mut F,
    ) -> Rc<ShapedLine>
    where
        F: FnMut(SharedString, Pixels, &TextRun) -> ShapedLine,
    {
        let raw_content = text_cmd.content.as_str();
        let style_key = ShapedTextStyleKey {
            base_font: base_font.clone(),
            bold: text_cmd.bold,
            size_bits: text_cmd.size.to_bits(),
            color_bits: [
                text_cmd.color.r.to_bits(),
                text_cmd.color.g.to_bits(),
                text_cmd.color.b.to_bits(),
                text_cmd.color.a.to_bits(),
            ],
            content_hash: fnv1a_64(raw_content.as_bytes()),
            content_len: raw_content.len(),
        };

        if let Some(idx) = self
            .entries
            .iter()
            .rposition(|entry| entry.matches(&style_key, raw_content))
        {
            if idx + 1 == self.entries.len() {
                return Rc::clone(&self.entries[idx].shaped);
            }
            let hit = self
                .entries
                .remove(idx)
                .expect("checked shaped text cache index");
            let shaped = Rc::clone(&hit.shaped);
            self.entries.push_back(hit);
            return shaped;
        }

        let (raw_multiline, normalized_text) = if raw_content.contains('\n') {
            (
                Some(Box::<str>::from(raw_content)),
                SharedString::from(raw_content.replace('\n', " ")),
            )
        } else {
            (None, SharedString::new(raw_content))
        };

        let mut font = base_font.clone();
        if text_cmd.bold {
            font.weight = FontWeight::SEMIBOLD;
        }
        let run = TextRun {
            len: normalized_text.len(),
            font,
            color: to_hsla(text_cmd.color),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = Rc::new(shape_fn(normalized_text.clone(), px(text_cmd.size), &run));

        if self.entries.capacity() == 0 {
            self.entries.reserve_exact(SHAPED_TEXT_CACHE_CAPACITY);
        }
        if self.entries.len() >= SHAPED_TEXT_CACHE_CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back(ShapedTextCacheEntry {
            style_key,
            raw_multiline,
            normalized_text,
            shaped: Rc::clone(&shaped),
        });
        shaped
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Clone)]
struct PreparedChartText {
    shaped: Rc<ShapedLine>,
    line_height: Pixels,
    local_offset: gpui::Point<Pixels>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChartSceneCacheKey {
    size_w: u32,
    size_h: u32,
    cursor: Option<(u32, u32)>,
    is_dark: bool,
    entrance_progress: u32,
    data_progress: u32,
    scrub_secs: Option<u32>,
    zoom_start: u32,
    zoom_end: u32,
    hidden_series_hash: u64,
    replay_epoch: u64,
}

fn hash_hidden_series(hidden: &[bool]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hidden.hash(&mut hasher);
    hasher.finish()
}

fn scene_cache_key(
    state: &ChartState,
    animate: bool,
    size: Size,
    is_dark: bool,
) -> ChartSceneCacheKey {
    ChartSceneCacheKey {
        size_w: size.width.to_bits(),
        size_h: size.height.to_bits(),
        cursor: state.cursor.map(|p| (p.x.to_bits(), p.y.to_bits())),
        is_dark,
        entrance_progress: state.entrance_progress(animate).to_bits(),
        data_progress: state.data_progress(animate).to_bits(),
        scrub_secs: draki_runtime::anim_debug::anim_scrub_secs().map(f32::to_bits),
        zoom_start: state.zoom_start.to_bits(),
        zoom_end: state.zoom_end.to_bits(),
        hidden_series_hash: hash_hidden_series(&state.hidden_series),
        replay_epoch: state.last_replay_epoch,
    }
}

struct CachedChartScene {
    key: ChartSceneCacheKey,
    hidden_series: Vec<bool>,
    spec: Arc<ChartSpec>,
    scene: Rc<ChartScene>,
    shaped_base_font: Option<Font>,
    shaped_texts: Rc<[Option<PreparedChartText>]>,
}

fn cached_or_render(
    state: &mut GpuiChartState,
    spec: &Arc<ChartSpec>,
    size: Size,
    is_dark: bool,
) -> Rc<ChartScene> {
    let key = scene_cache_key(&state.inner, spec.animate, size, is_dark);
    if let Some(cached) = &state.cached_scene
        && cached.key == key
        && cached.hidden_series.as_slice() == state.inner.hidden_series.as_slice()
        && (Arc::ptr_eq(&cached.spec, spec) || cached.spec.as_ref() == spec.as_ref())
    {
        return Rc::clone(&cached.scene);
    }
    let scene = Rc::new(render_chart_scene(spec, &state.inner, size, is_dark));
    state.cached_scene = Some(CachedChartScene {
        key,
        hidden_series: state.inner.hidden_series.clone(),
        spec: Arc::clone(spec),
        scene: Rc::clone(&scene),
        shaped_base_font: None,
        shaped_texts: Rc::from([]),
    });
    scene
}

fn build_prepared_chart_texts<F>(
    commands: &[DrawCommand],
    base_font: &Font,
    run_cache: &mut ShapedTextRunCache,
    shape_fn: &mut F,
) -> Rc<[Option<PreparedChartText>]>
where
    F: FnMut(SharedString, Pixels, &TextRun) -> ShapedLine,
{
    if !commands
        .iter()
        .any(|cmd| matches!(cmd, DrawCommand::Text(t) if !t.content.is_empty()))
    {
        return Rc::from([]);
    }

    let mut slots = Vec::with_capacity(commands.len());
    for cmd in commands {
        match cmd {
            DrawCommand::Text(t) if !t.content.is_empty() => {
                let shaped = run_cache.get_or_shape(base_font, t, shape_fn);
                let line_height = px(t.size * 1.25);
                let dx = match t.align_x {
                    TextAlignH::Left => px(0.0),
                    TextAlignH::Center => -shaped.width * 0.5,
                    TextAlignH::Right => -shaped.width,
                };
                let dy = match t.align_y {
                    TextAlignV::Top => px(0.0),
                    TextAlignV::Center => -line_height * 0.5,
                    TextAlignV::Bottom => -line_height,
                };
                let local_offset = point(px(t.position.x) + dx, px(t.position.y) + dy);
                slots.push(Some(PreparedChartText {
                    shaped,
                    line_height,
                    local_offset,
                }));
            }
            _ => slots.push(None),
        }
    }
    Rc::from(slots)
}

fn cached_or_render_with_shaped_texts<F>(
    state: &mut GpuiChartState,
    spec: &Arc<ChartSpec>,
    size: Size,
    is_dark: bool,
    base_font: &Font,
    mut shape_fn: F,
) -> (Rc<ChartScene>, Rc<[Option<PreparedChartText>]>)
where
    F: FnMut(SharedString, Pixels, &TextRun) -> ShapedLine,
{
    let scene = cached_or_render(state, spec, size, is_dark);
    let GpuiChartState {
        cached_scene,
        shaped_text_cache,
        ..
    } = state;
    let cached = cached_scene
        .as_mut()
        .expect("cached_or_render always populates cached_scene");
    if cached.shaped_base_font.as_ref() != Some(base_font) {
        cached.shaped_texts = build_prepared_chart_texts(
            &cached.scene.commands,
            base_font,
            shaped_text_cache,
            &mut shape_fn,
        );
        cached.shaped_base_font = Some(base_font.clone());
    }
    (scene, Rc::clone(&cached.shaped_texts))
}

#[derive(Default)]
struct GpuiChartState {
    inner: ChartState,
    last_tick: Option<Instant>,
    cached_scene: Option<CachedChartScene>,
    shaped_text_cache: ShapedTextRunCache,
}

impl GpuiChartState {
    fn tick(&mut self, spec: &ChartSpec, now: Instant) -> bool {
        let data_changed = self.inner.sync_spec(spec);
        let dt = self
            .last_tick
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(0.0);
        let running = self.inner.tick(spec.animate, dt) || data_changed;
        self.last_tick = if running { Some(now) } else { None };
        running
    }
}

/// Sizing mode for a [`DrakiChart`] axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartAxisSize {
    Fixed(Pixels),
    Fill,
    Shrink,
    Portion(f32),
}

/// Self-driven GPUI 0.3 chart element powered by [`draki_chart`].
pub struct DrakiChart {
    id: ElementId,
    spec: ChartSpec,
    is_dark: bool,
    debug_id: Option<String>,
    width: ChartAxisSize,
    height: ChartAxisSize,
    on_point_click: Option<Rc<ChartClickCallback>>,
}

impl DrakiChart {
    pub fn new(id: impl Into<ElementId>, spec: ChartSpec, is_dark: bool) -> Self {
        Self {
            id: id.into(),
            spec,
            is_dark,
            debug_id: None,
            width: ChartAxisSize::Fill,
            height: ChartAxisSize::Fixed(px(220.0)),
            on_point_click: None,
        }
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = ChartAxisSize::Fixed(width);
        self
    }

    pub fn width_fill(mut self) -> Self {
        self.width = ChartAxisSize::Fill;
        self
    }

    pub fn width_shrink(mut self) -> Self {
        self.width = ChartAxisSize::Shrink;
        self
    }

    pub fn width_portion(mut self, portion: f32) -> Self {
        self.width = ChartAxisSize::Portion(portion);
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = ChartAxisSize::Fixed(height);
        self
    }

    pub fn height_fill(mut self) -> Self {
        self.height = ChartAxisSize::Fill;
        self
    }

    pub fn height_shrink(mut self) -> Self {
        self.height = ChartAxisSize::Shrink;
        self
    }

    pub fn height_portion(mut self, portion: f32) -> Self {
        self.height = ChartAxisSize::Portion(portion);
        self
    }

    pub fn with_debug_id(mut self, debug_id: impl Into<String>) -> Self {
        self.debug_id = Some(debug_id.into());
        self
    }

    pub fn on_point_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(ChartClickEvent, &mut Window, &mut App) + 'static,
    {
        self.on_point_click = Some(Rc::new(Box::new(handler)));
        self
    }
}

pub struct DrakiChartLayoutState {
    box_el: AnyElement,
    state_rc: Rc<RefCell<GpuiChartState>>,
    effective_spec: Arc<ChartSpec>,
}

impl Element for DrakiChart {
    type RequestLayoutState = DrakiChartLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let effective_cow = effective_chart_spec_cow(&self.spec, self.debug_id.as_deref());
        let now = Instant::now();

        let state_rc = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<Rc<RefCell<GpuiChartState>>>, _win| {
                let rc = prev.unwrap_or_else(|| Rc::new(RefCell::new(GpuiChartState::default())));
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(RefCell::new(GpuiChartState::default()))
        };

        let (effective_spec, still_running) = {
            let mut st = state_rc.borrow_mut();
            let effective_spec = if let Some(cached) = &st.cached_scene
                && cached.spec.as_ref() == effective_cow.as_ref()
            {
                Arc::clone(&cached.spec)
            } else {
                Arc::new(effective_cow.into_owned())
            };
            if draki_runtime::chart_debug::is_chart_debug_active()
                && let Some(id) = self.debug_id.as_deref()
            {
                st.inner
                    .report_devtools_if_changed(id, &effective_spec, self.is_dark);
            }
            let running =
                st.tick(&effective_spec, now) || st.inner.is_animating(effective_spec.animate);
            (effective_spec, running)
        };

        if still_running {
            window.request_animation_frame();
        }

        let mut box_div = div().flex_shrink_0();
        box_div = match self.width {
            ChartAxisSize::Fixed(w) => box_div.w(w),
            ChartAxisSize::Fill => box_div.w_full(),
            ChartAxisSize::Shrink => box_div.w_auto(),
            ChartAxisSize::Portion(p) => box_div.flex_grow(p).flex_basis(px(0.0)),
        };
        box_div = match self.height {
            ChartAxisSize::Fixed(h) => box_div.h(h),
            ChartAxisSize::Fill => box_div.h_full(),
            ChartAxisSize::Shrink => box_div.h_auto(),
            ChartAxisSize::Portion(p) => box_div.flex_grow(p).flex_basis(px(0.0)),
        };
        let mut box_el = box_div.into_any_element();
        let layout_id = box_el.request_layout(window, cx);

        (
            layout_id,
            DrakiChartLayoutState {
                box_el,
                state_rc,
                effective_spec,
            },
        )
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        layout_state.box_el.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        layout_state.box_el.paint(window, cx);

        let chart_size = Size::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let effective = &layout_state.effective_spec;

        let has_interactive_legend = effective.show_legend && effective.interactive_legend;
        let has_point_click = self.on_point_click.is_some();
        let hover_interactive = effective.show_tooltip || has_interactive_legend || has_point_click;
        let click_interactive = has_interactive_legend || effective.zoomable || has_point_click;

        // Register pointer move / click / release / scroll handlers only when interactive.
        if hover_interactive || effective.zoomable {
            let state_move = Rc::clone(&layout_state.state_rc);
            let spec_move = Arc::clone(effective);
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if !hover_interactive && !state_move.borrow().inner.is_panning {
                    return;
                }
                let local = if bounds.contains(&ev.position) {
                    Some(Point::new(
                        f32::from(ev.position.x - bounds.origin.x),
                        f32::from(ev.position.y - bounds.origin.y),
                    ))
                } else {
                    None
                };
                let changed = state_move
                    .borrow_mut()
                    .inner
                    .on_pointer_move(local, chart_size, &spec_move);
                if changed {
                    window.refresh();
                }
            });
        }

        if click_interactive {
            let state_down = Rc::clone(&layout_state.state_rc);
            let spec_down = Arc::clone(effective);
            let is_dark = self.is_dark;
            let on_click = self.on_point_click.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !bounds.contains(&ev.position)
                {
                    return;
                }
                let local = Point::new(
                    f32::from(ev.position.x - bounds.origin.x),
                    f32::from(ev.position.y - bounds.origin.y),
                );
                let (outcome, is_panning) = {
                    let mut st = state_down.borrow_mut();
                    if !has_interactive_legend
                        && !(spec_down.zoomable && st.inner.is_zoomed())
                        && on_click.is_none()
                    {
                        return;
                    }
                    if on_click.is_some() || spec_down.show_tooltip {
                        st.inner.cursor = Some(local);
                    }
                    let hit_scene = cached_or_render(&mut st, &spec_down, chart_size, is_dark);
                    let outcome = st.inner.on_pointer_down(
                        local,
                        &hit_scene,
                        &spec_down,
                        ev.click_count.min(255) as u8,
                    );
                    (outcome, st.inner.is_panning)
                };
                let point_handled = on_click.is_some() && outcome.clicked_point.is_some();
                let chrome_redraw = outcome.needs_redraw && outcome.clicked_point.is_none();
                let chrome_handled = chrome_redraw || is_panning;
                if point_handled || chrome_handled {
                    cx.stop_propagation();
                }
                if let Some(clicked) = outcome.clicked_point
                    && let Some(cb) = on_click.as_ref()
                {
                    cb(clicked, window, cx);
                }
                if point_handled || chrome_redraw {
                    window.refresh();
                }
            });

            if effective.zoomable {
                let state_up = Rc::clone(&layout_state.state_rc);
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, _cx| {
                    if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left {
                        return;
                    }
                    if state_up.borrow_mut().inner.on_pointer_up() {
                        window.refresh();
                    }
                });

                let state_scroll = Rc::clone(&layout_state.state_rc);
                let spec_scroll = Arc::clone(effective);
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !bounds.contains(&ev.position) {
                        return;
                    }
                    let dy = match ev.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y) / 24.0,
                    };
                    let local = Point::new(
                        f32::from(ev.position.x - bounds.origin.x),
                        f32::from(ev.position.y - bounds.origin.y),
                    );
                    if state_scroll.borrow_mut().inner.on_scroll(
                        local,
                        dy,
                        chart_size,
                        &spec_scroll,
                    ) {
                        cx.stop_propagation();
                        window.refresh();
                    }
                });
            }
        }

        let base_font = window.text_style().font();
        let text_system = window.text_system().clone();
        let (scene, shaped_texts) = {
            let mut st = layout_state.state_rc.borrow_mut();
            cached_or_render_with_shaped_texts(
                &mut st,
                effective,
                chart_size,
                self.is_dark,
                &base_font,
                |text, font_size, run| {
                    text_system.shape_line(text, font_size, std::slice::from_ref(run), None)
                },
            )
        };
        let mut idx = 0usize;
        paint_gpui_commands(
            &scene.commands,
            Some(shaped_texts.as_ref()),
            &mut idx,
            bounds.origin,
            window,
            cx,
        );
    }
}

#[inline]
fn to_hsla(c: ChartColor) -> Hsla {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
    .into()
}

#[inline]
fn to_gpui_pt(p: Point, origin: gpui::Point<Pixels>) -> gpui::Point<Pixels> {
    point(origin.x + px(p.x), origin.y + px(p.y))
}

fn build_gpui_path(builder: &mut PathBuilder, cmds: &[PathCmd], origin: gpui::Point<Pixels>) {
    for cmd in cmds {
        match *cmd {
            PathCmd::MoveTo(p) => builder.move_to(to_gpui_pt(p, origin)),
            PathCmd::LineTo(p) => builder.line_to(to_gpui_pt(p, origin)),
            // GPUI `PathBuilder::cubic_bezier_to` takes `(to, control_a, control_b)`.
            PathCmd::CubicTo { c1, c2, to } => {
                builder.cubic_bezier_to(
                    to_gpui_pt(to, origin),
                    to_gpui_pt(c1, origin),
                    to_gpui_pt(c2, origin),
                );
            }
            PathCmd::Close => builder.close(),
        }
    }
}

fn new_stroke_builder(style: &StrokeStyle) -> PathBuilder {
    let mut b = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: style.width.max(0.5),
        line_cap: if style.round_cap {
            LineCap::Round
        } else {
            LineCap::Butt
        },
        line_join: if style.round_join {
            LineJoin::Round
        } else {
            LineJoin::Miter
        },
        ..StrokeOptions::default()
    }));
    if let Some([d, g]) = style.dash {
        b = b.dash_array(&[px(d.max(1.0)), px(g.max(1.0))]);
    }
    b
}

/// Paints an engine-agnostic [`ChartScene`] onto the active GPUI [`Window`] at `origin`.
pub fn paint_gpui_chart_scene(
    scene: &ChartScene,
    origin: gpui::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let mut idx = 0usize;
    paint_gpui_commands(&scene.commands, None, &mut idx, origin, window, cx);
}

fn paint_gpui_commands(
    commands: &[DrawCommand],
    shaped_texts: Option<&[Option<PreparedChartText>]>,
    idx: &mut usize,
    origin: gpui::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    while *idx < commands.len() {
        let cmd_idx = *idx;
        let cmd = &commands[cmd_idx];
        *idx += 1;
        match cmd {
            DrawCommand::PushClip(rect) => {
                let clip_bounds = Bounds::new(
                    point(origin.x + px(rect.x), origin.y + px(rect.y)),
                    size(px(rect.width.max(0.0)), px(rect.height.max(0.0))),
                );
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: clip_bounds,
                    }),
                    |window| {
                        paint_gpui_commands(commands, shaped_texts, idx, origin, window, cx);
                    },
                );
            }
            DrawCommand::PopClip => {
                return;
            }
            DrawCommand::FillPath {
                commands: pcmds,
                color,
            } => {
                let mut builder =
                    PathBuilder::default().with_style(PathStyle::Fill(FillOptions::default()));
                build_gpui_path(&mut builder, pcmds, origin);
                if let Ok(path) = builder.build() {
                    window.paint_path(path, to_hsla(*color));
                }
            }
            DrawCommand::StrokePath {
                commands: pcmds,
                stroke,
            } => {
                let mut builder = new_stroke_builder(stroke);
                build_gpui_path(&mut builder, pcmds, origin);
                if let Ok(path) = builder.build() {
                    window.paint_path(path, to_hsla(stroke.color));
                }
            }
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                let b = Bounds::new(
                    point(origin.x + px(rect.x), origin.y + px(rect.y)),
                    size(px(rect.width.max(0.0)), px(rect.height.max(0.0))),
                );
                window.paint_quad(quad(
                    b,
                    Corners::all(px(*radius)),
                    to_hsla(*color),
                    Edges::all(px(0.0)),
                    Hsla::transparent_black(),
                    BorderStyle::Solid,
                ));
            }
            DrawCommand::StrokeRect {
                rect,
                stroke,
                radius,
            } => {
                let b = Bounds::new(
                    point(origin.x + px(rect.x), origin.y + px(rect.y)),
                    size(px(rect.width.max(0.0)), px(rect.height.max(0.0))),
                );
                window.paint_quad(quad(
                    b,
                    Corners::all(px(*radius)),
                    Hsla::transparent_black(),
                    Edges::all(px(stroke.width)),
                    to_hsla(stroke.color),
                    BorderStyle::Solid,
                ));
            }
            DrawCommand::FillCircle {
                center,
                radius,
                color,
            } => {
                let r = radius.max(0.5);
                let b = Bounds::new(
                    point(origin.x + px(center.x - r), origin.y + px(center.y - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                );
                window.paint_quad(quad(
                    b,
                    Corners::all(px(r)),
                    to_hsla(*color),
                    Edges::all(px(0.0)),
                    Hsla::transparent_black(),
                    BorderStyle::Solid,
                ));
            }
            DrawCommand::StrokeCircle {
                center,
                radius,
                stroke,
            } => {
                let r = radius.max(0.5);
                let b = Bounds::new(
                    point(origin.x + px(center.x - r), origin.y + px(center.y - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                );
                window.paint_quad(quad(
                    b,
                    Corners::all(px(r)),
                    Hsla::transparent_black(),
                    Edges::all(px(stroke.width)),
                    to_hsla(stroke.color),
                    BorderStyle::Solid,
                ));
            }
            DrawCommand::Line { from, to, stroke } => {
                let mut builder = new_stroke_builder(stroke);
                builder.move_to(to_gpui_pt(*from, origin));
                builder.line_to(to_gpui_pt(*to, origin));
                if let Ok(path) = builder.build() {
                    window.paint_path(path, to_hsla(stroke.color));
                }
            }
            DrawCommand::Text(t) => {
                if t.content.is_empty() {
                    continue;
                }
                if let Some(prepared) = shaped_texts
                    .and_then(|slots| slots.get(cmd_idx))
                    .and_then(Option::as_ref)
                {
                    let pos = point(
                        origin.x + prepared.local_offset.x,
                        origin.y + prepared.local_offset.y,
                    );
                    let _ = prepared.shaped.paint(
                        pos,
                        prepared.line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    continue;
                }
                let text = if t.content.contains('\n') {
                    SharedString::from(t.content.replace('\n', " "))
                } else {
                    SharedString::new(&t.content)
                };
                let mut font = window.text_style().font();
                if t.bold {
                    font.weight = FontWeight::SEMIBOLD;
                }
                let run = TextRun {
                    len: text.len(),
                    font,
                    color: to_hsla(t.color),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let font_size = px(t.size);
                let line_height = px(t.size * 1.25);
                let shaped = window
                    .text_system()
                    .shape_line(text, font_size, &[run], None);
                let dx = match t.align_x {
                    TextAlignH::Left => px(0.0),
                    TextAlignH::Center => -shaped.width * 0.5,
                    TextAlignH::Right => -shaped.width,
                };
                let dy = match t.align_y {
                    TextAlignV::Top => px(0.0),
                    TextAlignV::Center => -line_height * 0.5,
                    TextAlignV::Bottom => -line_height,
                };
                let pos = point(
                    origin.x + px(t.position.x) + dx,
                    origin.y + px(t.position.y) + dy,
                );
                let _ = shaped.paint(pos, line_height, TextAlign::Left, None, window, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn gpui_chart_state_ticks_entrance_idle_gap_and_data_updates_cleanly() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let mut spec = ChartSpec {
            kind: ChartKind::Bar,
            labels: vec!["A".into(), "B".into()],
            series: vec![ChartSeries {
                label: "Words".into(),
                values: vec![10.0, 20.0],
                ..ChartSeries::default()
            }],
            animate: true,
            ..ChartSpec::default()
        };

        let t0 = Instant::now();
        let mut st = GpuiChartState::default();
        assert!(st.tick(&spec, t0));
        assert!(st.tick(&spec, t0 + Duration::from_millis(200)));
        assert!(!st.tick(&spec, t0 + Duration::from_millis(900)));
        assert!(st.last_tick.is_none(), "settled chart must clear last_tick");
        assert!((st.inner.entrance_progress(true) - 1.0).abs() < 1e-4);

        // Update data after a 5-second idle gap: cleared last_tick ensures dt == 0 on first frame
        // rather than jumping past the 0.35s data transition.
        let t_update = t0 + Duration::from_secs(6);
        spec.series[0].values = vec![40.0, 80.0];
        assert!(st.tick(&spec, t_update));
        assert!(st.tick(&spec, t_update + Duration::from_millis(100)));
        let mid = st.inner.interpolated_values(&spec);
        assert!(mid[0][0] > 10.0 && mid[0][0] < 40.0);
        assert!(mid[0][1] > 20.0 && mid[0][1] < 80.0);

        // Transition finishes cleanly and clears last_tick again.
        assert!(!st.tick(&spec, t_update + Duration::from_millis(400)));
        assert!(st.last_tick.is_none());
        assert_eq!(st.inner.interpolated_values(&spec)[0], vec![40.0, 80.0]);

        // Non-animated spec settles immediately without requesting frames.
        spec.animate = false;
        spec.series[0].values = vec![100.0, 200.0];
        assert!(!st.tick(&spec, t_update + Duration::from_secs(1)));
        assert!(st.last_tick.is_none());
    }

    #[test]
    fn gpui_path_and_color_converters_preserve_channels_and_bezier_geometry() {
        let hsla = to_hsla(ChartColor::from_rgba8(59, 130, 246, 0.5));
        let rgba = Rgba::from(hsla);
        assert!((rgba.r - 59.0 / 255.0).abs() < 0.01);
        assert!((rgba.g - 130.0 / 255.0).abs() < 0.01);
        assert!((rgba.b - 246.0 / 255.0).abs() < 0.01);
        assert!((rgba.a - 0.5).abs() < 0.01);

        let mut builder = new_stroke_builder(&StrokeStyle::dashed(
            ChartColor::from_rgb8(99, 102, 241),
            2.0,
            6.0,
            4.0,
        ));
        build_gpui_path(
            &mut builder,
            &[
                PathCmd::MoveTo(Point::new(0.0, 10.0)),
                PathCmd::CubicTo {
                    c1: Point::new(10.0, 0.0),
                    c2: Point::new(20.0, 20.0),
                    to: Point::new(30.0, 10.0),
                },
                PathCmd::LineTo(Point::new(40.0, 10.0)),
            ],
            point(px(10.0), px(20.0)),
        );
        let built = builder.build();
        assert!(
            built.is_ok(),
            "dashed cubic bezier path should build cleanly"
        );
    }

    #[test]
    fn chart_scene_cache_hits_on_equal_fresh_arc_and_invalidates_on_content_or_data_anim_change() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let mut st = GpuiChartState::default();
        let make_spec = |vals: Vec<f32>| {
            Arc::new(ChartSpec {
                kind: ChartKind::Line,
                labels: vec!["A".into(), "B".into()],
                series: vec![ChartSeries {
                    label: "S".into(),
                    values: vals,
                    ..ChartSeries::default()
                }],
                animate: true,
                ..ChartSpec::default()
            })
        };
        let bounds = Size::new(320.0, 180.0);

        let spec1 = make_spec(vec![10.0, 20.0]);
        let t0 = Instant::now();
        let _ = st.tick(&spec1, t0);
        let _ = st.tick(&spec1, t0 + Duration::from_millis(900));
        let scene1 = cached_or_render(&mut st, &spec1, bounds, false);

        // Fresh Arc with identical ChartSpec content must hit the cache (no per-frame miss).
        let spec1_dup = make_spec(vec![10.0, 20.0]);
        assert!(!Arc::ptr_eq(&spec1, &spec1_dup));
        let scene1_hit = cached_or_render(&mut st, &spec1_dup, bounds, false);
        assert!(Rc::ptr_eq(&scene1, &scene1_hit));

        // Different ChartSpec content must invalidate even if allocator reuses a freed Arc address.
        drop(spec1);
        drop(spec1_dup);
        let spec2 = make_spec(vec![50.0, 90.0]);
        let scene2 = cached_or_render(&mut st, &spec2, bounds, false);
        assert!(!Rc::ptr_eq(&scene1, &scene2));

        // Advancing `data_anim_elapsed` must also invalidate the cached scene.
        let t1 = t0 + Duration::from_secs(2);
        let _ = st.tick(&spec2, t1);
        let _ = st.tick(&spec2, t1 + Duration::from_millis(100));
        let scene3 = cached_or_render(&mut st, &spec2, bounds, false);
        assert!(!Rc::ptr_eq(&scene2, &scene3));

        // Changing `anim_scrub_secs` must also invalidate `ChartSceneCacheKey`.
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.15));
        let scene_scrub_a = cached_or_render(&mut st, &spec2, bounds, false);
        let scene_scrub_a_hit = cached_or_render(&mut st, &spec2, bounds, false);
        assert!(Rc::ptr_eq(&scene_scrub_a, &scene_scrub_a_hit));
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.45));
        let scene_scrub_b = cached_or_render(&mut st, &spec2, bounds, false);
        assert!(!Rc::ptr_eq(&scene_scrub_a, &scene_scrub_b));
        draki_runtime::anim_debug::set_anim_scrub_secs(None);
    }

    #[test]
    fn chart_axis_portion_and_fill_sizing_drives_gpui_flex_layout_hit_bounds() {
        use gpui::{Context, Modifiers, ParentElement as _, Render, TestAppContext};

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        fn two_point_spec(series_label: &str) -> ChartSpec {
            ChartSpec {
                kind: ChartKind::Line,
                labels: vec!["T0".into(), "T1".into()],
                series: vec![ChartSeries {
                    label: series_label.into(),
                    values: vec![15.0, 15.0],
                    ..ChartSeries::default()
                }],
                show_legend: false,
                animate: false,
                ..ChartSpec::default()
            }
        }

        struct FlexRowChartsApp {
            hits: Rc<RefCell<Vec<String>>>,
        }

        impl Render for FlexRowChartsApp {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let left_hits = Rc::clone(&self.hits);
                let right_hits = Rc::clone(&self.hits);
                div()
                    .flex()
                    .flex_row()
                    .w(px(360.0))
                    .h(px(180.0))
                    .child(
                        DrakiChart::new("portion-left", two_point_spec("Left"), false)
                            .width_portion(1.0)
                            .height_fill()
                            .on_point_click(move |ev, _, _| {
                                left_hits.borrow_mut().push(ev.series_label);
                            }),
                    )
                    .child(
                        DrakiChart::new("portion-right", two_point_spec("Right"), false)
                            .width_portion(2.0)
                            .height_fill()
                            .on_point_click(move |ev, _, _| {
                                right_hits.borrow_mut().push(ev.series_label);
                            }),
                    )
            }
        }

        let hits = Rc::new(RefCell::new(Vec::new()));
        let mut cx = TestAppContext::single();
        let (_view, visual_cx) = cx.add_window_view(|_, _| FlexRowChartsApp {
            hits: Rc::clone(&hits),
        });
        visual_cx.run_until_parked();

        // 1:2 width_portion inside 360x180 lays out Left in [0..120] and Right in [120..360].
        let left_plot = render_chart_scene(
            &two_point_spec("Left"),
            &ChartState::default(),
            Size::new(120.0, 180.0),
            false,
        )
        .plot_rect
        .expect("left plot");
        let right_plot = render_chart_scene(
            &two_point_spec("Right"),
            &ChartState::default(),
            Size::new(240.0, 180.0),
            false,
        )
        .plot_rect
        .expect("right plot");

        let left_pt = point(
            px(left_plot.x + left_plot.width * 0.5),
            px(left_plot.y + left_plot.height * 0.5),
        );
        visual_cx.simulate_mouse_down(left_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        assert_eq!(hits.borrow().as_slice(), &["Left"]);

        let right_pt = point(
            px(120.0 + right_plot.x + right_plot.width * 0.5),
            px(right_plot.y + right_plot.height * 0.5),
        );
        visual_cx.simulate_mouse_down(right_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        assert_eq!(hits.borrow().as_slice(), &["Left", "Right"]);
    }

    #[test]
    fn shaped_axis_text_runs_reuse_across_frames_and_hover_and_invalidate_on_data_bounds_theme_font()
     {
        use gpui::{Context, Render, TestAppContext};
        use std::cell::Cell;

        let _guard = crate::test_support::AnimDebugGuard::lock();

        struct ProbeHost;
        impl Render for ProbeHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().w(px(360.0)).h(px(220.0))
            }
        }

        let mut cx = TestAppContext::single();
        let (_view, visual_cx) = cx.add_window_view(|_, _| ProbeHost);
        visual_cx.run_until_parked();

        visual_cx.update(|window, _app| {
            let text_system = window.text_system().clone();
            let base_font = window.text_style().font();
            let mut alt_font = base_font.clone();
            alt_font.weight = FontWeight::BOLD;

            let shape_calls = Cell::new(0usize);
            let shape_line = |text: SharedString, font_size: Pixels, run: &TextRun| {
                shape_calls.set(shape_calls.get() + 1);
                text_system.shape_line(text, font_size, std::slice::from_ref(run), None)
            };

            let make_spec = |vals: Vec<f32>, labels: Vec<&str>| {
                Arc::new(ChartSpec {
                    kind: ChartKind::Bar,
                    labels: labels.into_iter().map(String::from).collect(),
                    series: vec![ChartSeries {
                        label: "Throughput".into(),
                        values: vals,
                        ..ChartSeries::default()
                    }],
                    show_axes: true,
                    show_legend: true,
                    show_tooltip: true,
                    animate: false,
                    ..ChartSpec::default()
                })
            };

            let mut st = GpuiChartState::default();
            let bounds_a = Size::new(360.0, 220.0);
            let spec_a = make_spec(vec![10.0, 25.0, 40.0], vec!["Jan", "Feb", "Mar"]);
            let _ = st.tick(&spec_a, Instant::now());

            // 1. Initial paint shapes every visible axis/legend label once.
            let (scene_1, texts_1) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a,
                bounds_a,
                false,
                &base_font,
                &shape_line,
            );
            let initial_calls = shape_calls.get();
            assert!(
                initial_calls >= 4,
                "expected initial chart paint to shape axis & legend runs, got {initial_calls}"
            );

            // 2. Steady-frame repaint (and fresh identical Arc<ChartSpec>) performs ZERO shape calls
            // and returns the exact pre-prepared `Rc<[Option<PreparedChartText>]>` slice.
            shape_calls.set(0);
            let spec_a_dup = make_spec(vec![10.0, 25.0, 40.0], vec!["Jan", "Feb", "Mar"]);
            let (scene_2, texts_2) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a_dup,
                bounds_a,
                false,
                &base_font,
                &shape_line,
            );
            assert_eq!(
                shape_calls.get(),
                0,
                "steady-frame cache hit must shape 0 runs"
            );
            assert!(Rc::ptr_eq(&scene_1, &scene_2));
            assert!(Rc::ptr_eq(&texts_1, &texts_2));

            // 3. Hover cursor movement rebuilds `ChartScene`, while unchanged axis/legend runs hit
            // `ShapedTextRunCache` without re-shaping (only new tooltip text shapes).
            st.inner.cursor = Some(Point::new(120.0, 110.0));
            shape_calls.set(0);
            let (scene_hover, texts_hover) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a,
                bounds_a,
                false,
                &base_font,
                &shape_line,
            );
            assert!(!Rc::ptr_eq(&scene_1, &scene_hover));
            assert!(
                shape_calls.get() < initial_calls,
                "hover rebuild must reuse cached axis/legend runs ({} < {initial_calls})",
                shape_calls.get()
            );
            let reused_first = texts_1
                .iter()
                .flatten()
                .next()
                .expect("at least one prepared text in initial scene");
            let matching_hover = texts_hover
                .iter()
                .flatten()
                .any(|p| Rc::ptr_eq(&p.shaped, &reused_first.shaped));
            assert!(
                matching_hover,
                "hover scene must reuse identical Rc<ShapedLine> pointers for unchanged axis labels"
            );

            // 4. Bounds resize invalidates scene geometry and updates `local_offset` while reusing
            // unchanged shaped glyph runs.
            st.inner.cursor = None;
            let bounds_b = Size::new(520.0, 280.0);
            shape_calls.set(0);
            let (scene_resized, texts_resized) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a,
                bounds_b,
                false,
                &base_font,
                &shape_line,
            );
            assert!(!Rc::ptr_eq(&scene_1, &scene_resized));
            let any_offset_changed = texts_1
                .iter()
                .zip(texts_resized.iter())
                .filter_map(|(a, b)| a.as_ref().zip(b.as_ref()))
                .any(|(a, b)| a.local_offset != b.local_offset);
            assert!(
                any_offset_changed,
                "resizing chart bounds must recompute local text offsets"
            );

            // 5. Theme toggle (`is_dark = true`) changes label colors and invalidates shaped runs.
            shape_calls.set(0);
            let (_scene_dark, texts_dark) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a,
                bounds_b,
                true,
                &base_font,
                &shape_line,
            );
            assert!(
                shape_calls.get() >= 4,
                "switching light -> dark theme must re-shape colored text runs, got {}",
                shape_calls.get()
            );
            let first_dark = texts_dark.iter().flatten().next().unwrap();
            assert!(!Rc::ptr_eq(&first_dark.shaped, &reused_first.shaped));

            // 6. Font change invalidates `shaped_base_font` even when `ChartScene` hits!
            shape_calls.set(0);
            let (scene_font, texts_font) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_a,
                bounds_b,
                true,
                &alt_font,
                &shape_line,
            );
            assert!(
                shape_calls.get() >= 4,
                "changing base font must re-shape runs even on ChartScene hit"
            );
            assert!(!Rc::ptr_eq(&texts_dark, &texts_font));
            let _ = scene_font;

            // 7. Data change invalidates `ChartScene` and shapes newly introduced labels.
            let spec_b = make_spec(vec![1500.0, 3200.0, 4800.0], vec!["Q1", "Q2", "Q3"]);
            let _ = st.tick(&spec_b, Instant::now());
            shape_calls.set(0);
            let (_scene_data, _texts_data) = cached_or_render_with_shaped_texts(
                &mut st,
                &spec_b,
                bounds_b,
                true,
                &alt_font,
                &shape_line,
            );
            assert!(
                shape_calls.get() >= 3,
                "updating chart data/labels must shape new axis labels"
            );

            // 8. Bounded LRU eviction caps `ShapedTextRunCache` at `SHAPED_TEXT_CACHE_CAPACITY`.
            for idx in 0..(SHAPED_TEXT_CACHE_CAPACITY + 40) {
                let synthetic = draki_chart::TextCmd {
                    content: format!("tick-label-{idx}\nsub"),
                    position: Point::new(0.0, 0.0),
                    size: 11.0,
                    color: ChartColor::from_rgb8(180, 180, 190),
                    align_x: TextAlignH::Left,
                    align_y: TextAlignV::Top,
                    bold: false,
                };
                let mut f = shape_line;
                let _ = st
                    .shaped_text_cache
                    .get_or_shape(&base_font, &synthetic, &mut f);
                assert!(
                    st.shaped_text_cache.len() <= SHAPED_TEXT_CACHE_CAPACITY,
                    "shaped text run cache exceeded capacity: {}",
                    st.shaped_text_cache.len()
                );
            }
            assert_eq!(st.shaped_text_cache.len(), SHAPED_TEXT_CACHE_CAPACITY);
        });
    }

    #[test]
    fn chart_mousedown_propagates_empty_space_clicks_and_stops_on_interactive_hits() {
        use gpui::{
            Context, InteractiveElement as _, Modifiers, ParentElement as _, Render, TestAppContext,
        };
        use std::cell::Cell;

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let chart = DrakiChart::new("axis-probe", ChartSpec::default(), false)
            .width_fill()
            .height_shrink();
        assert!(matches!(chart.width, ChartAxisSize::Fill));
        assert!(matches!(chart.height, ChartAxisSize::Shrink));
        let chart_portion = chart.width_portion(2.0).height_portion(3.0);
        assert!(matches!(chart_portion.width, ChartAxisSize::Portion(p) if (p - 2.0).abs() < 1e-6));
        assert!(
            matches!(chart_portion.height, ChartAxisSize::Portion(p) if (p - 3.0).abs() < 1e-6)
        );

        struct ChartClickApp {
            parent_clicks: Rc<Cell<usize>>,
            point_events: Rc<RefCell<Vec<ChartClickEvent>>>,
            spec: ChartSpec,
        }

        impl Render for ChartClickApp {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let parent_clicks = Rc::clone(&self.parent_clicks);
                let point_events = Rc::clone(&self.point_events);
                div()
                    .w(px(300.0))
                    .h(px(200.0))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        parent_clicks.set(parent_clicks.get() + 1);
                    })
                    .child(
                        DrakiChart::new("stop-prop-chart", self.spec.clone(), false)
                            .width(px(300.0))
                            .height(px(200.0))
                            .on_point_click(move |ev, _, _| {
                                point_events.borrow_mut().push(ev);
                            }),
                    )
            }
        }

        let spec = ChartSpec {
            kind: ChartKind::Line,
            labels: vec!["A".into(), "B".into(), "C".into()],
            series: vec![ChartSeries {
                label: "S".into(),
                values: vec![10.0, 20.0, 30.0],
                ..ChartSeries::default()
            }],
            show_legend: true,
            animate: false,
            ..ChartSpec::default()
        };
        let ref_scene = render_chart_scene(
            &spec,
            &ChartState::default(),
            Size::new(300.0, 200.0),
            false,
        );
        let plot = ref_scene.plot_rect.expect("plot rect");
        let datum_pt = point(
            px(plot.x + plot.width * 0.5),
            px(plot.y + plot.height * 0.5),
        );
        let legend_hit = &ref_scene.legend_hits[0].rect;
        let legend_pt = point(px(legend_hit.x + 4.0), px(legend_hit.y + 4.0));

        let mut hidden_ref_state = ChartState::default();
        hidden_ref_state.toggle_series(0);
        let hidden_ref_scene =
            render_chart_scene(&spec, &hidden_ref_state, Size::new(300.0, 200.0), false);
        let hidden_legend_hit = &hidden_ref_scene.legend_hits[0].rect;
        let hidden_legend_pt = point(px(hidden_legend_hit.x + 4.0), px(hidden_legend_hit.y + 4.0));

        let parent_clicks = Rc::new(Cell::new(0));
        let point_events = Rc::new(RefCell::new(Vec::new()));
        let mut cx = TestAppContext::single();
        let (_view, visual_cx) = cx.add_window_view(|_, _| ChartClickApp {
            parent_clicks: Rc::clone(&parent_clicks),
            point_events: Rc::clone(&point_events),
            spec,
        });
        visual_cx.run_until_parked();

        // 1. Clicking empty margin space (top-left corner outside plot and legend) bubbles to parent.
        visual_cx.simulate_mouse_move(point(px(2.0), px(2.0)), None, Modifiers::none());
        visual_cx.simulate_mouse_down(
            point(px(2.0), px(2.0)),
            MouseButton::Left,
            Modifiers::none(),
        );
        visual_cx.run_until_parked();
        assert_eq!(
            parent_clicks.get(),
            1,
            "empty-space click inside chart bounds must bubble to parent matching Iced"
        );
        assert!(point_events.borrow().is_empty());

        // 2. Clicking the middle datum point stops propagation and delivers exact ChartClickEvent.
        visual_cx.simulate_mouse_move(datum_pt, None, Modifiers::none());
        visual_cx.simulate_mouse_down(datum_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        {
            let events = point_events.borrow();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].series_index, 0);
            assert_eq!(events[0].series_label, "S");
            assert_eq!(events[0].point_index, 1);
            assert_eq!(events[0].label, "B");
            assert!((events[0].value - 20.0).abs() < 1e-6);
        }
        assert_eq!(
            parent_clicks.get(),
            1,
            "clicking a chart datum must call cx.stop_propagation()"
        );

        // 3. Clicking an interactive legend item stops propagation without firing on_point_click,
        // and actually hides series 0 so subsequent plot clicks bubble until toggled back on.
        visual_cx.simulate_mouse_move(legend_pt, None, Modifiers::none());
        visual_cx.simulate_mouse_down(legend_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        assert_eq!(
            parent_clicks.get(),
            1,
            "clicking an interactive legend item must call cx.stop_propagation()"
        );
        assert_eq!(
            point_events.borrow().len(),
            1,
            "legend toggle must not invoke on_point_click"
        );

        visual_cx.simulate_mouse_move(datum_pt, None, Modifiers::none());
        visual_cx.simulate_mouse_down(datum_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        assert_eq!(point_events.borrow().len(), 1);
        assert_eq!(
            parent_clicks.get(),
            2,
            "with all series hidden via legend toggle, plot click has no datum hit and bubbles"
        );

        visual_cx.simulate_mouse_move(hidden_legend_pt, None, Modifiers::none());
        visual_cx.simulate_mouse_down(hidden_legend_pt, MouseButton::Left, Modifiers::none());
        visual_cx.run_until_parked();
        assert_eq!(parent_clicks.get(), 2);
        assert_eq!(point_events.borrow().len(), 1);

        // 4. A chart WITHOUT on_point_click must bubble plot-center clicks across non-interactive
        // and legend-enabled (tooltip off & on) configurations, while still stopping on legend hits.
        struct NonInteractiveChartClickApp {
            parent_clicks: Rc<Cell<usize>>,
            spec: ChartSpec,
        }
        impl Render for NonInteractiveChartClickApp {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let parent_clicks = Rc::clone(&self.parent_clicks);
                div()
                    .w(px(300.0))
                    .h(px(200.0))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        parent_clicks.set(parent_clicks.get() + 1);
                    })
                    .child(
                        DrakiChart::new("non-interactive-chart", self.spec.clone(), false)
                            .width(px(300.0))
                            .height(px(200.0)),
                    )
            }
        }

        let base_non_interactive = ChartSpec {
            kind: ChartKind::Line,
            labels: vec!["Start".into(), "End".into()],
            series: vec![ChartSeries {
                label: "Ops".into(),
                values: vec![20.0, 20.0],
                ..ChartSeries::default()
            }],
            show_tooltip: false,
            show_legend: false,
            animate: false,
            ..ChartSpec::default()
        };
        let non_int_scene = render_chart_scene(
            &base_non_interactive,
            &ChartState::default(),
            Size::new(300.0, 200.0),
            false,
        );
        let non_int_plot = non_int_scene.plot_rect.expect("non-interactive plot rect");
        let non_int_center = point(
            px(non_int_plot.x + non_int_plot.width * 0.5),
            px(non_int_plot.y + non_int_plot.height * 0.5),
        );

        let non_interactive_parent_clicks = Rc::new(Cell::new(0));
        let mut cx2 = TestAppContext::single();
        let (_view2, visual_cx2) = cx2.add_window_view(|_, _| NonInteractiveChartClickApp {
            parent_clicks: Rc::clone(&non_interactive_parent_clicks),
            spec: base_non_interactive.clone(),
        });
        visual_cx2.run_until_parked();
        visual_cx2.simulate_mouse_move(non_int_center, None, Modifiers::none());
        visual_cx2.simulate_mouse_down(non_int_center, MouseButton::Left, Modifiers::none());
        visual_cx2.run_until_parked();
        assert_eq!(
            non_interactive_parent_clicks.get(),
            1,
            "non-interactive LineChart plot-center click must bubble to parent"
        );

        for show_tooltip in [false, true] {
            let mut legend_only_spec = base_non_interactive.clone();
            legend_only_spec.show_legend = true;
            legend_only_spec.show_tooltip = show_tooltip;
            let lo_scene = render_chart_scene(
                &legend_only_spec,
                &ChartState::default(),
                Size::new(300.0, 200.0),
                false,
            );
            let lo_plot = lo_scene.plot_rect.expect("legend-only plot rect");
            let lo_center = point(
                px(lo_plot.x + lo_plot.width * 0.5),
                px(lo_plot.y + lo_plot.height * 0.5),
            );
            let lo_legend_rect = &lo_scene.legend_hits[0].rect;
            let lo_legend_pt = point(px(lo_legend_rect.x + 4.0), px(lo_legend_rect.y + 4.0));

            let legend_only_parent_clicks = Rc::new(Cell::new(0));
            let mut cx3 = TestAppContext::single();
            let (_view3, visual_cx3) = cx3.add_window_view(|_, _| NonInteractiveChartClickApp {
                parent_clicks: Rc::clone(&legend_only_parent_clicks),
                spec: legend_only_spec,
            });
            visual_cx3.run_until_parked();

            visual_cx3.simulate_mouse_down(lo_center, MouseButton::Left, Modifiers::none());
            visual_cx3.run_until_parked();
            assert_eq!(
                legend_only_parent_clicks.get(),
                1,
                "LineChart without on_point_click must bubble plot clicks (show_tooltip={show_tooltip})"
            );

            visual_cx3.simulate_mouse_down(lo_legend_pt, MouseButton::Left, Modifiers::none());
            visual_cx3.run_until_parked();
            assert_eq!(
                legend_only_parent_clicks.get(),
                1,
                "interactive legend click without on_point_click must stop propagation (show_tooltip={show_tooltip})"
            );
        }
    }

    #[test]
    fn gpui_chart_skips_live_snapshot_reporting_when_dormant_and_reports_when_active() {
        use gpui::{Render, TestAppContext};

        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();
        assert!(!draki_runtime::chart_debug::is_chart_debug_active());

        struct ChartHost;
        impl Render for ChartHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let spec = ChartSpec {
                    kind: ChartKind::Line,
                    labels: vec!["A".into(), "B".into()],
                    series: vec![ChartSeries {
                        label: "Ops".into(),
                        values: vec![12.0, 24.0],
                        ..ChartSeries::default()
                    }],
                    animate: false,
                    ..ChartSpec::default()
                };
                DrakiChart::new("chart-u2", spec, true).with_debug_id("u:2")
            }
        }

        let mut cx = TestAppContext::single();
        let (_view, visual_cx) = cx.add_window_view(|_window, _cx| ChartHost);
        visual_cx.run_until_parked();
        assert!(
            draki_runtime::chart_debug::live_charts().is_empty(),
            "dormant chart must not allocate or report LiveChartSnapshot"
        );

        draki_runtime::chart_debug::set_chart_debug_active(true);
        visual_cx.update(|window, _app| window.refresh());
        visual_cx.run_until_parked();
        let live = draki_runtime::chart_debug::live_charts();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].chart_id, "u:2");
    }
}
