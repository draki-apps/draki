//! Zero-JSON-runtime GPUI 0.3 GPU vector player for compile-time baked Lottie assets.
//!
//! Persists per-element playback state inside GPUI's native element state tree
//! (`window.with_element_state`) and drives smooth VSync playback via
//! `window.request_animation_frame()`, obeying `draki_runtime::anim_debug`
//! pause, time-scale, scrub, and replay controls.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, LineCap, LineJoin, Path, PathBuilder, PathStyle,
    Pixels, Refineable as _, Rgba, StrokeOptions, StyleRefinement, Styled, Window, div, point, px,
};
use web_time::Instant;

/// Maximum per-tick elapsed wall-clock step to prevent violent jumps after window stalls.
const MAX_TICK_DT_SECS: f32 = 0.25;
/// Minimum rendered stroke width in logical pixels so hairline strokes remain visible.
const MIN_STROKE_WIDTH_PX: f32 = 0.5;

/// `const`-constructible RGBA helper from 8-bit RGB channels and floating-point alpha (`0.0..=1.0`).
#[inline]
pub const fn rgba8(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba {
        r: (r as f32) / 255.0,
        g: (g as f32) / 255.0,
        b: (b as f32) / 255.0,
        a,
    }
}

/// Compile-time baked vector shape command inside a [`DrakiLottieSpec`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrakiLottieShape {
    pub op_start: usize,
    pub op_len: usize,
    pub pt_start: usize,
    pub fill: Option<Rgba>,
    pub stroke: Option<Rgba>,
    pub stroke_width: f32,
    pub line_cap: u8,
    pub line_join: u8,
}

/// Compile-time baked Lottie asset specification referencing static opcode, coordinate,
/// shape, frame, and timeline tables with zero runtime JSON parsing.
#[derive(Debug, Clone, Copy)]
pub struct DrakiLottieSpec {
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub ops: &'static [u8],
    pub pts: &'static [f32],
    pub shapes: &'static [DrakiLottieShape],
    pub frames: &'static [(usize, usize)],
    pub timeline: &'static [usize],
}

#[derive(Debug, Clone, Copy)]
struct LottiePlayback {
    spec: &'static DrakiLottieSpec,
    speed: f32,
    looping: bool,
    playing: bool,
}

#[derive(Debug, Clone, Copy)]
struct LottieViewport {
    origin_x: f32,
    origin_y: f32,
    scale: f32,
}

impl LottieViewport {
    fn new(origin_x: f32, origin_y: f32, scale: f32) -> Option<Self> {
        if !origin_x.is_finite() || !origin_y.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(Self {
            origin_x,
            origin_y,
            scale,
        })
    }

    #[inline]
    fn transform_point(self, x: f32, y: f32) -> Option<gpui::Point<Pixels>> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let tx = self.origin_x + x * self.scale;
        let ty = self.origin_y + y * self.scale;
        if !tx.is_finite() || !ty.is_finite() {
            return None;
        }
        Some(point(px(tx), px(ty)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LottiePathCacheKey {
    spec_ptr: usize,
    frame_idx: usize,
    origin_x_bits: u32,
    origin_y_bits: u32,
    width_bits: u32,
    height_bits: u32,
}

impl LottiePathCacheKey {
    fn new(spec: &DrakiLottieSpec, frame_idx: usize, bounds: Bounds<Pixels>) -> Self {
        Self {
            spec_ptr: spec as *const DrakiLottieSpec as usize,
            frame_idx,
            origin_x_bits: f32::from(bounds.origin.x).to_bits(),
            origin_y_bits: f32::from(bounds.origin.y).to_bits(),
            width_bits: f32::from(bounds.size.width).to_bits(),
            height_bits: f32::from(bounds.size.height).to_bits(),
        }
    }
}

#[derive(Debug)]
struct CachedLottieShapePath {
    path: Path,
    base_color: Rgba,
}

#[derive(Debug, Default)]
#[doc(hidden)]
pub struct LottieFramePathCache {
    cached: Option<(LottiePathCacheKey, Rc<Vec<CachedLottieShapePath>>)>,
}

impl LottieFramePathCache {
    pub fn new() -> Self {
        Self { cached: None }
    }

    pub fn clear(&mut self) {
        self.cached = None;
    }

    fn get_or_build(
        &mut self,
        spec: &DrakiLottieSpec,
        frame_idx: usize,
        bounds: Bounds<Pixels>,
    ) -> (Rc<Vec<CachedLottieShapePath>>, bool) {
        let key = LottiePathCacheKey::new(spec, frame_idx, bounds);
        if let Some((cached_key, paths)) = &self.cached
            && *cached_key == key
        {
            return (Rc::clone(paths), true);
        }
        let paths = Rc::new(build_lottie_frame_paths(spec, frame_idx, bounds));
        self.cached = Some((key, Rc::clone(&paths)));
        (paths, false)
    }

    #[doc(hidden)]
    pub fn get_or_build_stats(
        &mut self,
        spec: &DrakiLottieSpec,
        frame_idx: usize,
        bounds: Bounds<Pixels>,
    ) -> (usize, bool) {
        let (paths, hit) = self.get_or_build(spec, frame_idx, bounds);
        (paths.len(), hit)
    }
}

#[derive(Debug)]
struct GpuiLottieState {
    spec: &'static DrakiLottieSpec,
    accumulated_secs: f32,
    last_tick: Option<Instant>,
    last_replay_epoch: u64,
    path_cache: LottieFramePathCache,
}

impl GpuiLottieState {
    fn new(spec: &'static DrakiLottieSpec) -> Self {
        Self {
            spec,
            accumulated_secs: 0.0,
            last_tick: None,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            path_cache: LottieFramePathCache::new(),
        }
    }

    fn tick(&mut self, playback: LottiePlayback, now: Instant) -> (usize, bool) {
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        if !std::ptr::eq(self.spec, playback.spec) || replay_epoch != self.last_replay_epoch {
            self.spec = playback.spec;
            self.last_replay_epoch = replay_epoch;
            self.accumulated_secs = 0.0;
            self.last_tick = None;
            self.path_cache.clear();
        }

        if let Some(scrub_secs) = draki_runtime::anim_debug::anim_scrub_secs() {
            self.last_tick = None;
            let (frame_idx, _) =
                resolve_lottie_frame(playback.spec, playback.speed, playback.looping, scrub_secs);
            return (frame_idx, false);
        }

        if !playback.playing || draki_runtime::anim_debug::is_anim_paused() {
            self.last_tick = None;
            let (frame_idx, _) =
                resolve_lottie_frame(playback.spec, 1.0, playback.looping, self.accumulated_secs);
            return (frame_idx, false);
        }

        let time_scale = draki_runtime::anim_debug::anim_time_scale();
        let safe_scale = if time_scale.is_finite() && time_scale >= 0.0 {
            time_scale
        } else {
            0.0
        };
        let speed = if playback.speed.is_finite() && playback.speed > 0.0 {
            playback.speed
        } else {
            0.0
        };
        if speed == 0.0 {
            self.last_tick = None;
            let (frame_idx, _) =
                resolve_lottie_frame(playback.spec, 1.0, playback.looping, self.accumulated_secs);
            return (frame_idx, false);
        }
        if let Some(last) = self.last_tick {
            let dt = now.saturating_duration_since(last).as_secs_f32();
            let dt = if dt.is_finite() {
                dt.clamp(0.0, MAX_TICK_DT_SECS)
            } else {
                0.0
            };
            // Speed is applied to this tick only so changing it does not rescale history.
            self.accumulated_secs += dt * safe_scale * speed;
            if playback.looping {
                wrap_looping_playhead(&mut self.accumulated_secs, playback.spec);
            }
        }

        let (frame_idx, still_running) =
            resolve_lottie_frame(playback.spec, 1.0, playback.looping, self.accumulated_secs);
        self.last_tick = if still_running { Some(now) } else { None };
        (frame_idx, still_running)
    }
}

fn wrap_looping_playhead(playhead: &mut f32, spec: &DrakiLottieSpec) {
    if !playhead.is_finite() {
        *playhead = 0.0;
        return;
    }
    if spec.timeline.len() <= 1 || !spec.fps.is_finite() || spec.fps <= 0.0 {
        return;
    }
    let duration = spec.timeline.len() as f32 / spec.fps;
    if duration.is_finite() && duration > 0.0 {
        *playhead = playhead.rem_euclid(duration);
    }
}

/// Self-driven GPUI 0.3 GPU vector `<Lottie>` element.
pub struct DrakiLottie {
    id: ElementId,
    playback: LottiePlayback,
    style: StyleRefinement,
}

impl DrakiLottie {
    /// Creates a new [`DrakiLottie`] element defaulting to `speed = 1.0`, `looping = true`,
    /// `playing = true`, and intrinsic layout dimensions `(spec.width, spec.height)`.
    pub fn new(id: impl Into<ElementId>, spec: &'static DrakiLottieSpec) -> Self {
        Self {
            id: id.into(),
            playback: LottiePlayback {
                spec,
                speed: 1.0,
                looping: true,
                playing: true,
            },
            style: StyleRefinement::default(),
        }
    }

    /// Sets playback speed multiplier (`<= 0.0` or non-finite pauses frame progression).
    pub fn speed(mut self, speed: f32) -> Self {
        self.playback.speed = speed;
        self
    }

    /// Sets whether playback loops continuously (`true`) or stops on the final frame (`false`).
    pub fn looping(mut self, looping: bool) -> Self {
        self.playback.looping = looping;
        self
    }

    /// Sets whether playback is active (`true`) or paused (`false`).
    pub fn playing(mut self, playing: bool) -> Self {
        self.playback.playing = playing;
        self
    }
}

impl Styled for DrakiLottie {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Layout state persisted between `request_layout`, `prepaint`, and `paint` for [`DrakiLottie`].
pub struct DrakiLottieLayoutState {
    box_el: AnyElement,
    state_rc: Rc<RefCell<GpuiLottieState>>,
    frame_idx: usize,
}

impl Element for DrakiLottie {
    type RequestLayoutState = DrakiLottieLayoutState;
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
        let playback = self.playback;
        let now = Instant::now();

        let state_rc = if let Some(gid) = global_id {
            window.with_element_state(gid, |prev: Option<Rc<RefCell<GpuiLottieState>>>, _win| {
                let rc = prev.unwrap_or_else(|| {
                    Rc::new(RefCell::new(GpuiLottieState::new(playback.spec)))
                });
                (Rc::clone(&rc), rc)
            })
        } else {
            Rc::new(RefCell::new(GpuiLottieState::new(playback.spec)))
        };

        let (frame_idx, still_running) = state_rc.borrow_mut().tick(playback, now);

        if still_running {
            window.request_animation_frame();
        }

        let default_w = if playback.spec.width.is_finite() && playback.spec.width > 0.0 {
            playback.spec.width
        } else {
            0.0
        };
        let default_h = if playback.spec.height.is_finite() && playback.spec.height > 0.0 {
            playback.spec.height
        } else {
            0.0
        };
        let mut box_div = div().w(px(default_w)).h(px(default_h)).flex_shrink_0();
        box_div.style().refine(&self.style);
        let mut box_el = box_div.into_any_element();
        let layout_id = box_el.request_layout(window, cx);

        (
            layout_id,
            DrakiLottieLayoutState {
                box_el,
                state_rc,
                frame_idx,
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

        let opacity = self
            .style
            .opacity
            .filter(|v| v.is_finite())
            .map_or(1.0, |v| v.clamp(0.0, 1.0));
        if opacity <= 0.0 {
            return;
        }

        let spec = self.playback.spec;
        let frame_idx = layout_state.frame_idx;
        let (cached_paths, _) = layout_state
            .state_rc
            .borrow_mut()
            .path_cache
            .get_or_build(spec, frame_idx, bounds);
        if cached_paths.is_empty() {
            return;
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for shape_path in cached_paths.iter() {
                if let Some(hsla) = to_paint_hsla(shape_path.base_color, opacity) {
                    window.paint_path(shape_path.path.clone(), hsla);
                }
            }
        });
    }
}

/// Computes an aspect-preserving centered viewport `(offset_x, offset_y, scale)` fitting
/// `(spec_w, spec_h)` inside `(bounds_w, bounds_h)`.
///
/// Returns `None` if any dimension is non-finite, non-positive, or produces a non-finite scale.
pub fn compute_lottie_viewport(
    spec_w: f32,
    spec_h: f32,
    bounds_w: f32,
    bounds_h: f32,
) -> Option<(f32, f32, f32)> {
    if !spec_w.is_finite()
        || !spec_h.is_finite()
        || spec_w <= 0.0
        || spec_h <= 0.0
        || !bounds_w.is_finite()
        || !bounds_h.is_finite()
        || bounds_w <= 0.0
        || bounds_h <= 0.0
    {
        return None;
    }
    let scale = (bounds_w / spec_w).min(bounds_h / spec_h);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let ox = (bounds_w - spec_w * scale) * 0.5;
    let oy = (bounds_h - spec_h * scale) * 0.5;
    if !ox.is_finite() || !oy.is_finite() {
        return None;
    }
    Some((ox, oy, scale))
}

/// Resolves `(frame_idx, still_running)` for `spec` at `elapsed_secs`.
///
/// Guards empty timelines, non-finite/non-positive `fps` or `speed`, and negative/NaN/infinite
/// `elapsed_secs` deterministically across platforms.
pub fn resolve_lottie_frame(
    spec: &DrakiLottieSpec,
    speed: f32,
    looping: bool,
    elapsed_secs: f32,
) -> (usize, bool) {
    let len = spec.timeline.len();
    if len == 0 {
        return (0, false);
    }
    let first = spec.timeline[0];
    if len == 1 || !spec.fps.is_finite() || spec.fps <= 0.0 || !speed.is_finite() || speed <= 0.0 {
        return (first, false);
    }

    let last = len - 1;
    let clamped_elapsed = if elapsed_secs.is_nan() {
        0.0
    } else {
        f64::from(elapsed_secs).max(0.0)
    };
    let raw_tick_f = (clamped_elapsed * f64::from(spec.fps) * f64::from(speed)).floor();
    if !raw_tick_f.is_finite() {
        return if looping {
            (first, true)
        } else {
            (spec.timeline[last], false)
        };
    }

    if looping {
        let wrapped = (raw_tick_f % (len as f64)) as usize;
        let frame_idx = spec.timeline.get(wrapped).copied().unwrap_or(first);
        (frame_idx, true)
    } else {
        let raw_tick = if raw_tick_f >= (last as f64) {
            last
        } else {
            raw_tick_f as usize
        };
        let frame_idx = spec.timeline.get(raw_tick).copied().unwrap_or(first);
        (frame_idx, raw_tick < last)
    }
}

/// Resolves the slice of baked shapes belonging to `frame_idx`, returning `None` if `frame_idx`
/// or the shape range is out of bounds or overflows.
pub fn resolve_frame_shapes(
    spec: &DrakiLottieSpec,
    frame_idx: usize,
) -> Option<&'static [DrakiLottieShape]> {
    let &(shape_start, shape_len) = spec.frames.get(frame_idx)?;
    let shape_end = shape_start.checked_add(shape_len)?;
    spec.shapes.get(shape_start..shape_end)
}

#[inline]
fn map_line_cap(code: u8) -> LineCap {
    match code {
        1 => LineCap::Round,
        2 => LineCap::Square,
        _ => LineCap::Butt,
    }
}

#[inline]
fn map_line_join(code: u8) -> LineJoin {
    match code {
        1 => LineJoin::Round,
        2 => LineJoin::Bevel,
        _ => LineJoin::Miter,
    }
}

#[inline]
fn resolve_stroke_options(shape: &DrakiLottieShape, scale: f32) -> Option<StrokeOptions> {
    if !shape.stroke_width.is_finite()
        || shape.stroke_width < 0.0
        || !scale.is_finite()
        || scale <= 0.0
    {
        return None;
    }
    let scaled_width = shape.stroke_width * scale;
    if !scaled_width.is_finite() {
        return None;
    }
    Some(StrokeOptions {
        line_width: scaled_width.max(MIN_STROKE_WIDTH_PX),
        line_cap: map_line_cap(shape.line_cap),
        line_join: map_line_join(shape.line_join),
        ..StrokeOptions::default()
    })
}

#[inline]
fn to_paint_hsla(color: Rgba, opacity: f32) -> Option<Hsla> {
    if !color.r.is_finite()
        || !color.g.is_finite()
        || !color.b.is_finite()
        || !color.a.is_finite()
        || !opacity.is_finite()
    {
        return None;
    }
    let alpha = (color.a * opacity).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return None;
    }
    Some(Hsla::from(Rgba {
        r: color.r.clamp(0.0, 1.0),
        g: color.g.clamp(0.0, 1.0),
        b: color.b.clamp(0.0, 1.0),
        a: alpha,
    }))
}

fn apply_shape_ops(
    spec: &DrakiLottieSpec,
    shape: &DrakiLottieShape,
    viewport: LottieViewport,
    builder: &mut PathBuilder,
) -> Option<usize> {
    let op_end = shape.op_start.checked_add(shape.op_len)?;
    let ops = spec.ops.get(shape.op_start..op_end)?;

    let mut applied_ops = 0usize;
    let mut pi = shape.pt_start;
    for &op in ops {
        match op {
            0 => {
                let Some(end) = pi.checked_add(2) else {
                    break;
                };
                let Some(&[x, y]) = spec.pts.get(pi..end) else {
                    break;
                };
                let Some(p) = viewport.transform_point(x, y) else {
                    break;
                };
                builder.move_to(p);
                pi = end;
                applied_ops += 1;
            }
            1 => {
                let Some(end) = pi.checked_add(2) else {
                    break;
                };
                let Some(&[x, y]) = spec.pts.get(pi..end) else {
                    break;
                };
                let Some(p) = viewport.transform_point(x, y) else {
                    break;
                };
                builder.line_to(p);
                pi = end;
                applied_ops += 1;
            }
            2 => {
                let Some(end) = pi.checked_add(6) else {
                    break;
                };
                let Some(&[cx1, cy1, cx2, cy2, x, y]) = spec.pts.get(pi..end) else {
                    break;
                };
                let (Some(c1), Some(c2), Some(to)) = (
                    viewport.transform_point(cx1, cy1),
                    viewport.transform_point(cx2, cy2),
                    viewport.transform_point(x, y),
                ) else {
                    break;
                };
                // GPUI `PathBuilder::cubic_bezier_to` takes `(to, control_a, control_b)`.
                builder.cubic_bezier_to(to, c1, c2);
                pi = end;
                applied_ops += 1;
            }
            3 => {
                builder.close();
                applied_ops += 1;
            }
            _ => {}
        }
    }

    Some(applied_ops)
}

fn build_shape_fill_path(
    spec: &DrakiLottieSpec,
    shape: &DrakiLottieShape,
    viewport: LottieViewport,
) -> Option<(Path, usize)> {
    let mut builder = PathBuilder::fill();
    let applied_ops = apply_shape_ops(spec, shape, viewport, &mut builder)?;
    if applied_ops == 0 {
        return None;
    }
    let path = builder.build().ok()?;
    Some((path, applied_ops))
}

fn build_shape_stroke_path(
    spec: &DrakiLottieSpec,
    shape: &DrakiLottieShape,
    viewport: LottieViewport,
) -> Option<(Path, usize)> {
    let options = resolve_stroke_options(shape, viewport.scale)?;
    let mut builder =
        PathBuilder::stroke(px(options.line_width)).with_style(PathStyle::Stroke(options));
    let applied_ops = apply_shape_ops(spec, shape, viewport, &mut builder)?;
    if applied_ops == 0 {
        return None;
    }
    let path = builder.build().ok()?;
    Some((path, applied_ops))
}

fn build_lottie_frame_paths(
    spec: &DrakiLottieSpec,
    frame_idx: usize,
    bounds: Bounds<Pixels>,
) -> Vec<CachedLottieShapePath> {
    if spec.timeline.is_empty() {
        return Vec::new();
    }
    let Some((ox, oy, scale)) = compute_lottie_viewport(
        spec.width,
        spec.height,
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ) else {
        return Vec::new();
    };
    let Some(viewport) = LottieViewport::new(
        f32::from(bounds.origin.x) + ox,
        f32::from(bounds.origin.y) + oy,
        scale,
    ) else {
        return Vec::new();
    };
    let Some(shapes) = resolve_frame_shapes(spec, frame_idx) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(shapes.len() * 2);
    for shape in shapes {
        if let Some(fill_col) = shape.fill
            && to_paint_hsla(fill_col, 1.0).is_some()
            && let Some((path, _)) = build_shape_fill_path(spec, shape, viewport)
        {
            out.push(CachedLottieShapePath {
                path,
                base_color: fill_col,
            });
        }
        if let Some(stroke_col) = shape.stroke
            && to_paint_hsla(stroke_col, 1.0).is_some()
            && let Some((path, _)) = build_shape_stroke_path(spec, shape, viewport)
        {
            out.push(CachedLottieShapePath {
                path,
                base_color: stroke_col,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    const WHITE: Rgba = rgba8(255, 255, 255, 1.0);
    const BLACK: Rgba = rgba8(0, 0, 0, 1.0);

    static SAMPLE_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0), (0, 0), (0, 0)],
        timeline: &[2, 0, 1],
    };

    static ALT_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 80.0,
        height: 60.0,
        fps: 20.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0), (0, 0)],
        timeline: &[1, 0],
    };

    static SINGLE_FRAME_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 64.0,
        height: 64.0,
        fps: 24.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0)],
        timeline: &[0],
    };

    static EMPTY_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &[],
    };

    static INVALID_DIM_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: f32::NAN,
        height: -12.0,
        fps: 24.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0)],
        timeline: &[0],
    };

    const VALID_SHAPE: DrakiLottieShape = DrakiLottieShape {
        op_start: 0,
        op_len: 4,
        pt_start: 0,
        fill: Some(WHITE),
        stroke: Some(BLACK),
        stroke_width: 2.0,
        line_cap: 1,
        line_join: 1,
    };

    static VALID_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[0, 1, 2, 3],
        pts: &[0.0, 0.0, 40.0, 0.0, 50.0, 10.0, 60.0, 30.0, 40.0, 50.0],
        shapes: &[VALID_SHAPE],
        frames: &[(0, 1)],
        timeline: &[0],
    };

    static ANIMATED_VECTOR_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 120.0,
        height: 80.0,
        fps: 12.0,
        ops: &[0, 1, 2, 3],
        pts: &[10.0, 10.0, 70.0, 10.0, 90.0, 20.0, 90.0, 60.0, 40.0, 70.0],
        shapes: &[
            DrakiLottieShape {
                op_start: 0,
                op_len: 4,
                pt_start: 0,
                fill: Some(rgba8(59, 130, 246, 0.9)),
                stroke: Some(rgba8(15, 23, 42, 1.0)),
                stroke_width: 2.0,
                line_cap: 1,
                line_join: 2,
            },
            DrakiLottieShape {
                op_start: 0,
                op_len: 4,
                pt_start: 0,
                fill: Some(rgba8(16, 185, 129, 0.85)),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 2,
                line_join: 0,
            },
        ],
        frames: &[(0, 1), (1, 1)],
        timeline: &[0, 1],
    };

    static EMPTY_FRAMES_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &[0],
    };

    static OUT_OF_RANGE_SHAPES_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[0],
        pts: &[1.0, 2.0],
        shapes: &[VALID_SHAPE],
        frames: &[(0, 5), (usize::MAX, 2)],
        timeline: &[0, 1],
    };

    static TRUNCATED_OPS_AND_PTS_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        // Trailing Close(3) after every truncated op proves the decoder breaks rather than continues:
        // [0..2]: MoveTo(0), Close(3)             -> shape 1 (pt_start = 10 -> 1 float left)
        // [2..5]: MoveTo(0), LineTo(1), Close(3)  -> shape 2 (pt_start = 8  -> 3 floats left)
        // [5..8]: MoveTo(0), CubicTo(2), Close(3) -> shape 3 (pt_start = 4  -> 7 floats left)
        // [8..10]: Unknown(99), Close(3)          -> shape 4 (unknown op ignored, Close applies)
        ops: &[0, 3, 0, 1, 3, 0, 2, 3, 99, 3],
        pts: &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
        shapes: &[
            DrakiLottieShape {
                op_start: 8,
                op_len: 10,
                pt_start: 0,
                fill: Some(WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 0,
                op_len: 2,
                pt_start: 10,
                fill: Some(WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 2,
                op_len: 3,
                pt_start: 8,
                fill: Some(WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 5,
                op_len: 3,
                pt_start: 4,
                fill: Some(WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 8,
                op_len: 2,
                pt_start: 0,
                fill: Some(WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
        ],
        frames: &[(0, 5)],
        timeline: &[0],
    };

    static NON_FINITE_PTS_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[0, 3, 0, 1, 3, 0, 2, 3],
        pts: &[
            f32::NAN,
            0.0,
            f32::INFINITY,
            0.0,
            1.0,
            2.0,
            f32::MAX,
            0.0,
            1.0,
            2.0,
            3.0,
            4.0,
            5.0,
            f32::NEG_INFINITY,
            7.0,
            8.0,
        ],
        shapes: &[
            DrakiLottieShape {
                op_start: 0,
                op_len: 2,
                pt_start: 0,
                ..VALID_SHAPE
            },
            DrakiLottieShape {
                op_start: 0,
                op_len: 2,
                pt_start: 2,
                ..VALID_SHAPE
            },
            DrakiLottieShape {
                op_start: 2,
                op_len: 3,
                pt_start: 4,
                ..VALID_SHAPE
            },
            DrakiLottieShape {
                op_start: 5,
                op_len: 3,
                pt_start: 8,
                ..VALID_SHAPE
            },
        ],
        frames: &[(0, 4)],
        timeline: &[0],
    };

    #[test]
    fn resolve_lottie_frame_handles_looping_oneshot_speed_empty_and_invalid_inputs() {
        assert_eq!(
            resolve_lottie_frame(&EMPTY_SPEC, 1.0, true, 0.5),
            (0, false)
        );
        for elapsed in [0.0, 0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                resolve_lottie_frame(&SINGLE_FRAME_SPEC, 1.0, true, elapsed),
                (0, false)
            );
            assert_eq!(
                resolve_lottie_frame(&SINGLE_FRAME_SPEC, 1.0, false, elapsed),
                (0, false)
            );
        }

        // Looping across non-identity timeline [2, 0, 1] at 10 fps (exact wrap at t = 0.3s).
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, -0.5),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, 0.0),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, 0.15),
            (0, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, 0.3),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, 0.4),
            (0, true)
        );

        // One-shot with 2x speed clamps negative elapsed to frame 0 and completes at tick 2 (0.1s).
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, -0.5),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, 0.0),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, 0.05),
            (0, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, 0.1),
            (1, false)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, 0.5),
            (1, false)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 2.0, false, f32::MAX),
            (1, false)
        );

        // Non-finite elapsed timestamps resolve deterministically.
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, f32::NAN),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, f32::NEG_INFINITY),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, true, f32::INFINITY),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, false, f32::INFINITY),
            (1, false)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, false, f32::NEG_INFINITY),
            (2, true)
        );
        assert_eq!(
            resolve_lottie_frame(&SAMPLE_SPEC, 1.0, false, f32::NAN),
            (2, true)
        );

        // Zero, negative, or non-finite speed freezes playback on frame 0.
        for bad_speed in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                resolve_lottie_frame(&SAMPLE_SPEC, bad_speed, true, 0.5),
                (2, false),
                "bad speed {bad_speed:?} must stop playback on initial timeline frame"
            );
        }

        // Zero, negative, or non-finite fps freezes playback on frame 0.
        for bad_fps in [0.0, -24.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let bad_spec = DrakiLottieSpec {
                fps: bad_fps,
                ..SAMPLE_SPEC
            };
            assert_eq!(
                resolve_lottie_frame(&bad_spec, 1.0, true, 0.5),
                (2, false),
                "bad fps {bad_fps:?} must stop playback on initial timeline frame"
            );
        }
    }

    #[test]
    fn compute_lottie_viewport_centers_letterbox_pillarbox_and_rejects_invalid_inputs() {
        assert_eq!(
            compute_lottie_viewport(100.0, 100.0, 200.0, 100.0),
            Some((50.0, 0.0, 1.0))
        );
        assert_eq!(
            compute_lottie_viewport(100.0, 50.0, 100.0, 100.0),
            Some((0.0, 25.0, 1.0))
        );
        assert_eq!(
            compute_lottie_viewport(50.0, 100.0, 200.0, 200.0),
            Some((50.0, 0.0, 2.0))
        );
        // Downscaling (scale < 1.0) preserves aspect ratio and centers vertically.
        assert_eq!(
            compute_lottie_viewport(200.0, 100.0, 100.0, 100.0),
            Some((0.0, 25.0, 0.5))
        );

        assert_eq!(compute_lottie_viewport(0.0, 100.0, 200.0, 100.0), None);
        assert_eq!(compute_lottie_viewport(100.0, -5.0, 200.0, 100.0), None);
        assert_eq!(compute_lottie_viewport(100.0, 100.0, 0.0, 100.0), None);
        assert_eq!(compute_lottie_viewport(100.0, 100.0, 200.0, -1.0), None);
        assert_eq!(compute_lottie_viewport(f32::NAN, 100.0, 200.0, 100.0), None);
        assert_eq!(
            compute_lottie_viewport(100.0, 100.0, f32::INFINITY, 100.0),
            None
        );
        assert_eq!(
            compute_lottie_viewport(f32::MIN_POSITIVE, f32::MIN_POSITIVE, f32::MAX, f32::MAX),
            None
        );
        assert_eq!(
            compute_lottie_viewport(f32::MAX, f32::MAX, f32::MIN_POSITIVE, f32::MIN_POSITIVE),
            None
        );
    }

    #[test]
    fn gpui_lottie_state_tick_obeys_playback_pause_scrub_scale_replay_and_spec_swap() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        let t0 = Instant::now();
        let mut state = GpuiLottieState::new(&SAMPLE_SPEC);
        let oneshot = LottiePlayback {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: false,
            playing: true,
        };

        // 0.5x time scale: 200ms wall time -> 100ms effective -> tick 1 (frame 0).
        draki_runtime::anim_debug::set_anim_time_scale(0.5);
        assert_eq!(state.tick(oneshot, t0), (2, true));
        assert!(state.last_tick.is_some());
        let t1 = t0 + Duration::from_millis(200);
        assert_eq!(state.tick(oneshot, t1), (0, true));
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);

        // Backward clock skew (now < last_tick) saturates dt to 0 without rewinding.
        assert_eq!(state.tick(oneshot, t0), (0, true));
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);

        // Element-level playing=false from a running state clears last_tick and freezes playhead.
        assert!(state.last_tick.is_some());
        let paused_playback = LottiePlayback {
            playing: false,
            ..oneshot
        };
        assert_eq!(
            state.tick(paused_playback, t1 + Duration::from_millis(500)),
            (0, false)
        );
        assert!(state.last_tick.is_none());
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);

        // Re-anchor running state before testing global anim_debug pause so last_tick.is_some().
        let t_run = t1 + Duration::from_millis(600);
        assert_eq!(state.tick(oneshot, t_run), (0, true));
        assert!(state.last_tick.is_some());
        draki_runtime::anim_debug::set_anim_paused(true);
        assert_eq!(
            state.tick(oneshot, t_run + Duration::from_millis(500)),
            (0, false)
        );
        assert!(state.last_tick.is_none());
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);

        // Unpause and re-anchor running state, then scrub from a running state.
        draki_runtime::anim_debug::set_anim_paused(false);
        let t_before_scrub = t_run + Duration::from_millis(600);
        assert_eq!(state.tick(oneshot, t_before_scrub), (0, true));
        assert!(state.last_tick.is_some());
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.25));
        assert_eq!(
            state.tick(oneshot, t_before_scrub + Duration::from_millis(500)),
            (1, false)
        );
        assert!(state.last_tick.is_none());
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);

        // Clear scrub -> first tick re-anchors with dt = 0 (no 500ms jump).
        draki_runtime::anim_debug::set_anim_scrub_secs(None);
        draki_runtime::anim_debug::set_anim_time_scale(1.0);
        let t_after_scrub = t_before_scrub + Duration::from_millis(600);
        assert_eq!(state.tick(oneshot, t_after_scrub), (0, true));
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);
        assert!(state.last_tick.is_some());

        // Mid-flight replay while running resets playhead to exact 0.0 without advancing by dt.
        draki_runtime::anim_debug::trigger_anim_replay();
        let t_replay = t_after_scrub + Duration::from_millis(200);
        let looping = LottiePlayback {
            looping: true,
            ..oneshot
        };
        assert_eq!(state.tick(looping, t_replay), (2, true));
        assert!((state.accumulated_secs - 0.0).abs() < 1e-5);
        assert!(state.last_tick.is_some());

        // Advance by exact 120ms -> 0.12s -> frame 0, then complete one-shot with clamped 10s jump.
        let t_mid = t_replay + Duration::from_millis(120);
        assert_eq!(state.tick(looping, t_mid), (0, true));
        assert!((state.accumulated_secs - 0.12).abs() < 1e-4);
        let t_stall = t_mid + Duration::from_secs(10);
        assert_eq!(state.tick(oneshot, t_stall), (1, false));
        assert!(state.last_tick.is_none());
        assert!((state.accumulated_secs - (0.12 + MAX_TICK_DT_SECS)).abs() < 1e-4);

        // Swap spec pointer -> resets playhead to 0 for ALT_SPEC, and second tick advances ALT_SPEC
        // (20 fps, timeline [1, 0]: 60ms -> tick 1 -> frame 0) proving self.spec updated.
        let alt_playback = LottiePlayback {
            spec: &ALT_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        let t_swap = t_stall + Duration::from_millis(20);
        assert_eq!(state.tick(alt_playback, t_swap), (1, true));
        assert!((state.accumulated_secs - 0.0).abs() < 1e-5);
        assert_eq!(
            state.tick(alt_playback, t_swap + Duration::from_millis(60)),
            (0, true)
        );
        assert!((state.accumulated_secs - 0.06).abs() < 1e-4);
    }

    #[test]
    fn playhead_applies_speed_incrementally_and_wraps_modulo_loop_duration() {
        let _guard = crate::test_support::AnimDebugGuard::lock();
        draki_runtime::anim_debug::set_anim_time_scale(1.0);
        draki_runtime::anim_debug::set_anim_paused(false);
        draki_runtime::anim_debug::set_anim_scrub_secs(None);
        let t0 = Instant::now();
        let mut state = GpuiLottieState::new(&SAMPLE_SPEC);
        let slow = LottiePlayback {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        assert_eq!(state.tick(slow, t0).0, 2);
        let t1 = t0 + Duration::from_millis(50);
        state.tick(slow, t1);
        assert!((state.accumulated_secs - 0.05).abs() < 1e-4);
        let fast = LottiePlayback { speed: 2.0, ..slow };
        // 50ms at 2x adds 0.1s. Reinterpreting the whole 0.1s wall clock at 2x would yield 0.2s.
        state.tick(fast, t1 + Duration::from_millis(50));
        assert!((state.accumulated_secs - 0.15).abs() < 1e-3);
        let mut now = t1 + Duration::from_millis(50);
        for _ in 0..40 {
            now += Duration::from_millis(100);
            state.tick(fast, now);
            assert!(state.accumulated_secs.is_finite());
            assert!(state.accumulated_secs >= 0.0);
            assert!(
                state.accumulated_secs < 0.3 + 1e-3,
                "looping playhead must stay modulo 0.3s, got {}",
                state.accumulated_secs
            );
        }
    }

    #[test]
    fn shape_decoding_builds_fill_stroke_and_cubic_paths_and_guards_corrupt_data() {
        assert!(resolve_frame_shapes(&EMPTY_FRAMES_SPEC, 0).is_none());
        assert!(resolve_frame_shapes(&VALID_SPEC, 99).is_none());
        assert!(resolve_frame_shapes(&OUT_OF_RANGE_SHAPES_SPEC, 0).is_none());
        assert!(resolve_frame_shapes(&OUT_OF_RANGE_SHAPES_SPEC, 1).is_none());

        // Cap/join codes map deterministically with Butt/Miter fallback for unknown codes.
        assert_eq!(map_line_cap(0), LineCap::Butt);
        assert_eq!(map_line_cap(1), LineCap::Round);
        assert_eq!(map_line_cap(2), LineCap::Square);
        assert_eq!(map_line_cap(3), LineCap::Butt);
        assert_eq!(map_line_cap(u8::MAX), LineCap::Butt);

        assert_eq!(map_line_join(0), LineJoin::Miter);
        assert_eq!(map_line_join(1), LineJoin::Round);
        assert_eq!(map_line_join(2), LineJoin::Bevel);
        assert_eq!(map_line_join(3), LineJoin::Miter);
        assert_eq!(map_line_join(u8::MAX), LineJoin::Miter);

        // StrokeOptions scales width, clamps hairline 0.0 to MIN_STROKE_WIDTH_PX, and rejects invalid widths.
        let normal_opts = resolve_stroke_options(&VALID_SHAPE, 1.5).expect("scaled stroke options");
        assert_eq!(normal_opts.line_width, 3.0);
        assert_eq!(normal_opts.line_cap, LineCap::Round);
        assert_eq!(normal_opts.line_join, LineJoin::Round);

        let hairline = DrakiLottieShape {
            stroke_width: 0.0,
            line_cap: 2,
            line_join: 2,
            ..VALID_SHAPE
        };
        let hairline_opts =
            resolve_stroke_options(&hairline, 1.0).expect("hairline stroke options");
        assert_eq!(hairline_opts.line_width, MIN_STROKE_WIDTH_PX);
        assert_eq!(hairline_opts.line_cap, LineCap::Square);
        assert_eq!(hairline_opts.line_join, LineJoin::Bevel);

        for bad_sw in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let bad = DrakiLottieShape {
                stroke_width: bad_sw,
                ..VALID_SHAPE
            };
            assert!(resolve_stroke_options(&bad, 1.0).is_none());
        }
        let overflow_sw = DrakiLottieShape {
            stroke_width: f32::MAX,
            ..VALID_SHAPE
        };
        assert!(resolve_stroke_options(&overflow_sw, 2.0).is_none());
        assert!(resolve_stroke_options(&VALID_SHAPE, 0.0).is_none());
        assert!(resolve_stroke_options(&VALID_SHAPE, f32::NAN).is_none());

        // Valid shape builds both fill and stroke GPUI paths and applies all 4 ops.
        let vp = LottieViewport::new(10.0, 20.0, 1.5).expect("valid viewport");
        assert_eq!(
            vp.transform_point(4.0, 6.0),
            Some(point(px(16.0), px(29.0)))
        );
        let valid_shapes = resolve_frame_shapes(&VALID_SPEC, 0).expect("valid frame shapes");
        assert_eq!(valid_shapes.len(), 1);
        let (_, fill_ops) =
            build_shape_fill_path(&VALID_SPEC, &valid_shapes[0], vp).expect("valid fill path");
        assert_eq!(fill_ops, 4);
        let (_, stroke_ops) =
            build_shape_stroke_path(&VALID_SPEC, &hairline, vp).expect("valid stroke path");
        assert_eq!(stroke_ops, 4);

        // Empty op_len returns None for both fill and stroke paths.
        let empty_shape = DrakiLottieShape {
            op_len: 0,
            ..VALID_SHAPE
        };
        assert!(build_shape_fill_path(&VALID_SPEC, &empty_shape, vp).is_none());
        assert!(build_shape_stroke_path(&VALID_SPEC, &empty_shape, vp).is_none());

        // Invalid viewport inputs are rejected at LottieViewport construction.
        assert!(LottieViewport::new(f32::NAN, 0.0, 1.0).is_none());
        assert!(LottieViewport::new(0.0, f32::INFINITY, 1.0).is_none());
        assert!(LottieViewport::new(0.0, 0.0, 0.0).is_none());
        assert!(LottieViewport::new(0.0, 0.0, -1.0).is_none());
        assert!(LottieViewport::new(0.0, 0.0, f32::INFINITY).is_none());

        // Truncated op slices & point buffers gracefully return None or break before trailing Close.
        let unit_vp = LottieViewport::new(0.0, 0.0, 1.0).expect("unit viewport");
        let double_vp = LottieViewport::new(0.0, 0.0, 2.0).expect("double viewport");
        let bad_shapes =
            resolve_frame_shapes(&TRUNCATED_OPS_AND_PTS_SPEC, 0).expect("truncated shapes");
        assert_eq!(bad_shapes.len(), 5);
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &bad_shapes[0],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            None
        );
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &bad_shapes[1],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(0)
        );
        assert!(
            build_shape_fill_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[1], unit_vp).is_none()
        );
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &bad_shapes[2],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(1)
        );
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &bad_shapes[3],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(1)
        );
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &bad_shapes[4],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(1)
        );

        // Overflowing op_start and pt_start indices never panic.
        let op_overflow = DrakiLottieShape {
            op_start: usize::MAX,
            op_len: 1,
            pt_start: 0,
            ..VALID_SHAPE
        };
        assert!(build_shape_fill_path(&VALID_SPEC, &op_overflow, unit_vp).is_none());
        let cubic_overflow = DrakiLottieShape {
            op_start: 6,
            op_len: 2,
            pt_start: usize::MAX - 3,
            ..VALID_SHAPE
        };
        assert_eq!(
            apply_shape_ops(
                &TRUNCATED_OPS_AND_PTS_SPEC,
                &cubic_overflow,
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(0)
        );

        // Non-finite coordinates and transformed overflow break before trailing Close.
        let nf_shapes =
            resolve_frame_shapes(&NON_FINITE_PTS_SPEC, 0).expect("non-finite frame shapes");
        assert_eq!(
            apply_shape_ops(
                &NON_FINITE_PTS_SPEC,
                &nf_shapes[0],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(0)
        );
        assert_eq!(
            apply_shape_ops(
                &NON_FINITE_PTS_SPEC,
                &nf_shapes[1],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(0)
        );
        assert_eq!(
            apply_shape_ops(
                &NON_FINITE_PTS_SPEC,
                &nf_shapes[2],
                double_vp,
                &mut PathBuilder::fill()
            ),
            Some(1)
        );
        assert_eq!(
            apply_shape_ops(
                &NON_FINITE_PTS_SPEC,
                &nf_shapes[3],
                unit_vp,
                &mut PathBuilder::fill()
            ),
            Some(1)
        );

        // Color & opacity conversion preserves channels, clamps >1.0, and filters invalid/transparent values.
        let hsla = to_paint_hsla(rgba8(59, 130, 246, 0.8), 0.5).expect("valid hsla");
        let back = Rgba::from(hsla);
        assert!((back.r - 59.0 / 255.0).abs() < 0.01);
        assert!((back.g - 130.0 / 255.0).abs() < 0.01);
        assert!((back.b - 246.0 / 255.0).abs() < 0.01);
        assert!((back.a - 0.4).abs() < 0.01);

        let clamped = Rgba::from(
            to_paint_hsla(
                Rgba {
                    r: 1.5,
                    g: -0.2,
                    b: 0.5,
                    a: 2.0,
                },
                1.5,
            )
            .expect("clamped hsla"),
        );
        assert!((clamped.r - 1.0).abs() < 0.01);
        assert!(clamped.g.abs() < 0.01);
        assert!((clamped.b - 0.5).abs() < 0.01);
        assert!((clamped.a - 1.0).abs() < 0.01);

        assert!(to_paint_hsla(rgba8(255, 255, 255, 0.0), 1.0).is_none());
        assert!(to_paint_hsla(rgba8(255, 255, 255, -0.5), 1.0).is_none());
        assert!(to_paint_hsla(rgba8(255, 255, 255, 1.0), 0.0).is_none());
        assert!(to_paint_hsla(rgba8(255, 255, 255, 1.0), -0.5).is_none());
        assert!(to_paint_hsla(rgba8(255, 255, 255, 1.0), f32::NAN).is_none());
        assert!(to_paint_hsla(rgba8(255, 255, 255, 1.0), f32::INFINITY).is_none());
        assert!(
            to_paint_hsla(
                Rgba {
                    r: f32::NAN,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                1.0
            )
            .is_none()
        );
    }

    #[test]
    fn draki_lottie_renders_in_gpui_test_window_and_schedules_animation_frames() {
        use gpui::{Context, ParentElement as _, Render, TestAppContext, size};

        struct QuitOnDrop(TestAppContext);
        impl Drop for QuitOnDrop {
            fn drop(&mut self) {
                self.0.quit();
            }
        }

        let _guard = crate::test_support::AnimDebugGuard::lock();
        let child_sizes: Rc<RefCell<Vec<gpui::Size<Pixels>>>> = Rc::new(RefCell::new(Vec::new()));

        struct LottieTestView {
            playing: bool,
            use_alt: bool,
            child_sizes: Rc<RefCell<Vec<gpui::Size<Pixels>>>>,
        }

        impl Render for LottieTestView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let spec = if self.use_alt {
                    &VALID_SPEC
                } else {
                    &ANIMATED_VECTOR_SPEC
                };
                let child_sizes = Rc::clone(&self.child_sizes);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_children_prepainted(move |bounds, _, _| {
                        *child_sizes.borrow_mut() = bounds.iter().map(|b| b.size).collect();
                    })
                    .child(
                        DrakiLottie::new("hero-lottie", spec)
                            .speed(1.5)
                            .looping(true)
                            .playing(self.playing),
                    )
                    .child(
                        DrakiLottie::new("styled-lottie", &ANIMATED_VECTOR_SPEC)
                            .playing(false)
                            .w(px(180.0))
                            .h(px(90.0))
                            .opacity(0.75),
                    )
                    .child(
                        DrakiLottie::new("invalid-dim-lottie", &INVALID_DIM_SPEC)
                            .playing(false)
                            .opacity(0.0),
                    )
            }
        }

        let mut cx = TestAppContext::single();
        let _quit_guard = QuitOnDrop(cx.clone());
        let (view, visual_cx) = cx.add_window_view(|_, _| LottieTestView {
            playing: true,
            use_alt: false,
            child_sizes: Rc::clone(&child_sizes),
        });

        visual_cx.run_until_parked();
        assert_eq!(
            *child_sizes.borrow(),
            vec![
                size(px(120.0), px(80.0)),
                size(px(180.0), px(90.0)),
                size(px(0.0), px(0.0)),
            ]
        );

        // Only the active looping hero-lottie schedules a frame; paused siblings schedule 0.
        let scheduled = visual_cx.update(|window, app| window.simulate_next_frame(app));
        assert_eq!(
            scheduled, 1,
            "exactly one animation frame must be scheduled by the playing looping DrakiLottie"
        );
        visual_cx.run_until_parked();

        // Verify continuous looping re-scheduled a follow-up frame, then pause.
        let rescheduled = visual_cx.update(|window, app| {
            let count = window.simulate_next_frame(app);
            view.update(app, |this, cx| {
                this.playing = false;
                cx.notify();
            });
            count
        });
        assert_eq!(
            rescheduled, 1,
            "looping DrakiLottie must re-schedule an animation frame on subsequent frames"
        );
        visual_cx.run_until_parked();

        let scheduled_when_paused = visual_cx.update(|window, app| window.simulate_next_frame(app));
        assert_eq!(
            scheduled_when_paused, 0,
            "paused DrakiLottie must not schedule animation frames"
        );

        // Global anim_debug pause suppresses frame scheduling even when playing=true.
        draki_runtime::anim_debug::set_anim_paused(true);
        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                this.playing = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        assert_eq!(
            visual_cx.update(|window, app| window.simulate_next_frame(app)),
            0,
            "globally paused anim_debug must suppress animation frame scheduling"
        );
        draki_runtime::anim_debug::set_anim_paused(false);

        // Swapping to single-frame VALID_SPEC (100x100) updates intrinsic layout size and schedules 0 frames.
        visual_cx.update(|_window, app| {
            view.update(app, |this, cx| {
                this.use_alt = true;
                cx.notify();
            });
        });
        visual_cx.run_until_parked();
        assert_eq!(
            *child_sizes.borrow(),
            vec![
                size(px(100.0), px(100.0)),
                size(px(180.0), px(90.0)),
                size(px(0.0), px(0.0)),
            ]
        );
        assert_eq!(
            visual_cx.update(|window, app| window.simulate_next_frame(app)),
            0,
            "single-frame DrakiLottie must not schedule animation frames"
        );
    }
}
