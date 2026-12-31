//! Zero-JSON-runtime baked-frame SVG Lottie animation player for `draki-web-core`.
//!
//! Mirrors the compile-time baked asset format of `draki-iced-core::lottie` so `@draki/core`'s
//! baked Lottie tables (`ops`, `pts`, `shapes`, `frames`, `timeline`) render identically on Web.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use crate::style::{WebColor, trim_float};
use crate::vdom::{VElement, VHandlerFlags, VNamespace, VNode, serialize_vnodes_to_html};

/// Single baked vector shape inside a [`WebLottieSpec`] frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebLottieShape {
    pub op_start: usize,
    pub op_len: usize,
    pub pt_start: usize,
    pub fill: Option<WebColor>,
    pub stroke: Option<WebColor>,
    pub stroke_width: f32,
    pub line_cap: u8,
    pub line_join: u8,
}

/// Compile-time baked Lottie animation asset with flat path opcode/point tables.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebLottieSpec {
    pub width: f32,
    pub height: f32,
    pub fps: f32,
    pub ops: &'static [u8],
    pub pts: &'static [f32],
    pub shapes: &'static [WebLottieShape],
    pub frames: &'static [(usize, usize)],
    pub timeline: &'static [usize],
}

/// Declarative Lottie playback configuration attached to a [`crate::WebNode`].
#[derive(Debug, Clone, PartialEq)]
pub struct WebLottieProgram {
    pub key: String,
    pub spec: &'static WebLottieSpec,
    pub speed: f32,
    pub looping: bool,
    pub playing: bool,
}

impl WebLottieProgram {
    /// Creates a looping, playing Lottie program keyed by `key`.
    pub fn new(key: impl Into<String>, spec: &'static WebLottieSpec) -> Self {
        Self {
            key: key.into(),
            spec,
            speed: 1.0,
            looping: true,
            playing: true,
        }
    }

    /// Creates a looping, playing Lottie program whose state key falls back to the node's `draki_id`.
    pub fn from_spec(spec: &'static WebLottieSpec) -> Self {
        Self::new(String::new(), spec)
    }

    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    pub fn looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    pub fn playing(mut self, playing: bool) -> Self {
        self.playing = playing;
        self
    }

    /// Resolves `(frame_idx, still_running)` at `elapsed_secs`.
    pub fn resolve_frame(&self, elapsed_secs: f32) -> (usize, bool) {
        resolve_timeline_frame(self.spec, self.speed, self.looping, elapsed_secs)
    }
}

const MAX_TICK_DT_SECS: f32 = 0.25;

fn loop_duration_secs(spec: &WebLottieSpec) -> f32 {
    if spec.timeline.is_empty() || !spec.fps.is_finite() || spec.fps <= 0.0 {
        return 0.0;
    }
    spec.timeline.len() as f32 / spec.fps
}

fn resolve_timeline_frame(
    spec: &WebLottieSpec,
    speed: f32,
    looping: bool,
    elapsed_secs: f32,
) -> (usize, bool) {
    if spec.timeline.is_empty() {
        return (0, false);
    }
    if !spec.fps.is_finite() || spec.fps <= 0.0 || !speed.is_finite() || speed <= 0.0 {
        return (spec.timeline[0], false);
    }
    let clamped_elapsed = if elapsed_secs.is_finite() {
        elapsed_secs.max(0.0)
    } else {
        0.0
    };
    let raw_f = clamped_elapsed * spec.fps * speed;
    let raw_tick = if raw_f.is_finite() && raw_f >= 0.0 {
        raw_f as usize
    } else {
        spec.timeline.len().saturating_sub(1)
    };

    if looping {
        let frame_idx = spec
            .timeline
            .get(raw_tick % spec.timeline.len())
            .copied()
            .unwrap_or(0);
        (frame_idx, spec.timeline.len() > 1)
    } else {
        let last = spec.timeline.len() - 1;
        let frame_idx = spec
            .timeline
            .get(raw_tick.min(last))
            .copied()
            .unwrap_or(0);
        (frame_idx, raw_tick < last)
    }
}

#[derive(Debug, Clone)]
struct ManagedLottie {
    spec: &'static WebLottieSpec,
    speed: f32,
    looping: bool,
    playing: bool,
    /// Playhead position in spec timeline seconds (already scaled by active playback speed per tick).
    playhead_secs: f32,
    last_replay_epoch: u64,
    last_frame: Option<usize>,
    active: bool,
}

impl ManagedLottie {
    fn from_program(program: &WebLottieProgram) -> Self {
        Self {
            spec: program.spec,
            speed: program.speed,
            looping: program.looping,
            playing: program.playing,
            playhead_secs: 0.0,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            last_frame: None,
            active: false,
        }
    }

    fn resolve_current(&self) -> (usize, bool) {
        if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
            let (frame, _) =
                resolve_timeline_frame(self.spec, self.speed, self.looping, scrub);
            return (frame, false);
        }
        if !self.speed.is_finite() || self.speed <= 0.0 {
            let (frame, _) =
                resolve_timeline_frame(self.spec, 1.0, self.looping, self.playhead_secs);
            return (frame, false);
        }
        resolve_timeline_frame(self.spec, 1.0, self.looping, self.playhead_secs)
    }
}

/// Manages active Lottie playback timelines keyed by widget key across renders and `tick(dt)` calls.
#[derive(Debug, Default)]
pub struct WebLottieManager {
    entries: BTreeMap<String, ManagedLottie>,
    seen_keys: HashSet<String>,
    in_render: bool,
}

impl WebLottieManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a render pass; entries not visited before [`Self::end_render`] are pruned.
    pub fn begin_render(&mut self) {
        self.seen_keys.clear();
        self.in_render = true;
    }

    /// Synchronizes a declarative [`WebLottieProgram`] with its persistent playback state and
    /// returns the resolved baked frame index to render.
    pub fn evaluate(&mut self, key: &str, program: &WebLottieProgram) -> usize {
        if self.in_render {
            self.seen_keys.insert(key.to_string());
        }
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        let entry = self
            .entries
            .entry(key.to_string())
            .or_insert_with(|| ManagedLottie::from_program(program));

        if !std::ptr::eq(entry.spec, program.spec) {
            entry.spec = program.spec;
            entry.playhead_secs = 0.0;
            entry.last_frame = None;
        }
        if entry.last_replay_epoch != replay_epoch {
            entry.last_replay_epoch = replay_epoch;
            entry.playhead_secs = 0.0;
        }

        entry.speed = program.speed;
        entry.looping = program.looping;
        entry.playing = program.playing;

        let (frame_idx, still_running) = entry.resolve_current();
        let debug_frozen = draki_runtime::anim_debug::is_anim_paused()
            || draki_runtime::anim_debug::anim_scrub_secs().is_some();
        entry.last_frame = Some(frame_idx);
        entry.active = entry.playing && still_running && !debug_frozen;
        frame_idx
    }

    /// Completes a render pass and removes playback entries for unmounted Lottie nodes.
    pub fn end_render(&mut self) {
        if self.in_render {
            self.entries.retain(|key, _| self.seen_keys.contains(key));
            self.seen_keys.clear();
            self.in_render = false;
        }
    }

    /// Advances all playing Lottie timelines by `dt_secs` and returns `(any_still_active, any_frame_changed)`.
    pub fn tick(&mut self, dt_secs: f32) -> (bool, bool) {
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        let scrub = draki_runtime::anim_debug::anim_scrub_secs();
        let paused = draki_runtime::anim_debug::is_anim_paused();
        let scale = draki_runtime::anim_debug::anim_time_scale();
        let safe_dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.min(MAX_TICK_DT_SECS)
        } else {
            0.0
        };

        let mut any_active = false;
        let mut any_frame_changed = false;

        for entry in self.entries.values_mut() {
            if entry.last_replay_epoch != replay_epoch {
                entry.last_replay_epoch = replay_epoch;
                entry.playhead_secs = 0.0;
            }

            let (frame_idx, still_running) = if scrub.is_some() {
                entry.resolve_current()
            } else if !entry.playing || paused || !entry.speed.is_finite() || entry.speed <= 0.0 {
                let (frame, _) = entry.resolve_current();
                (frame, false)
            } else {
                entry.playhead_secs += safe_dt * scale * entry.speed;
                if !entry.playhead_secs.is_finite() {
                    entry.playhead_secs = 0.0;
                } else if entry.looping {
                    let duration = loop_duration_secs(entry.spec);
                    if duration > 0.0 {
                        entry.playhead_secs %= duration;
                        if entry.playhead_secs < 0.0 {
                            entry.playhead_secs += duration;
                        }
                    }
                }
                entry.resolve_current()
            };

            if entry.last_frame != Some(frame_idx) {
                entry.last_frame = Some(frame_idx);
                any_frame_changed = true;
            }
            entry.active = still_running;
            if still_running {
                any_active = true;
            }
        }

        (any_active, any_frame_changed)
    }

    /// Returns `true` while any mounted Lottie animation is actively advancing frames.
    pub fn has_active_animations(&self) -> bool {
        if draki_runtime::anim_debug::is_anim_paused()
            || draki_runtime::anim_debug::anim_scrub_secs().is_some()
        {
            return false;
        }
        self.entries.values().any(|entry| entry.active && entry.playing)
    }

    /// Returns the number of tracked Lottie animation entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no Lottie animations are currently tracked.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Resolves safe `(width, height)` viewBox dimensions for a [`WebLottieSpec`].
pub(crate) fn lottie_view_box_dims(spec: &WebLottieSpec) -> (f32, f32) {
    let w = if spec.width.is_finite() && spec.width > 0.0 {
        spec.width
    } else {
        100.0
    };
    let h = if spec.height.is_finite() && spec.height > 0.0 {
        spec.height
    } else {
        100.0
    };
    (w, h)
}

/// Decodes the shapes of `frame_idx` into structured SVG `<path>` [`VNode`] children.
pub(crate) fn build_lottie_frame_vnodes(spec: &WebLottieSpec, frame_idx: usize) -> Vec<VNode> {
    let Some(shapes) = resolve_frame_shapes(spec, frame_idx) else {
        return Vec::new();
    };
    let mut children = Vec::with_capacity(shapes.len());
    for shape in shapes {
        let Some(path_d) = build_shape_svg_path_d(spec, shape) else {
            continue;
        };
        let mut attrs = BTreeMap::new();
        attrs.insert("d".to_string(), path_d);
        attrs.insert(
            "fill".to_string(),
            shape
                .fill
                .map(|c| c.to_css())
                .unwrap_or_else(|| "none".to_string()),
        );
        if let Some(stroke) = shape.stroke
            && shape.stroke_width.is_finite()
            && shape.stroke_width > 0.0
        {
            attrs.insert("stroke".to_string(), stroke.to_css());
            attrs.insert("stroke-width".to_string(), trim_float(shape.stroke_width));
            let cap = match shape.line_cap {
                1 => "round",
                2 => "square",
                _ => "butt",
            };
            let join = match shape.line_join {
                1 => "round",
                2 => "bevel",
                _ => "miter",
            };
            attrs.insert("stroke-linecap".to_string(), cap.to_string());
            attrs.insert("stroke-linejoin".to_string(), join.to_string());
        }

        children.push(VNode::Element(VElement {
            tag: "path".to_string(),
            ns: VNamespace::Svg,
            draki_id: None,
            key: None,
            attrs,
            input_value: None,
            input_checked: None,
            is_void: false,
            raw_html: None,
            handlers: VHandlerFlags::default(),
            children: Vec::new(),
        }));
    }
    children
}

/// Renders a single baked Lottie frame into standalone `<svg data-widget="lottie" ...>` markup.
pub fn render_lottie_frame_svg(spec: &WebLottieSpec, frame_idx: usize) -> String {
    let (w, h) = lottie_view_box_dims(spec);
    let mut attrs = BTreeMap::new();
    attrs.insert("xmlns".to_string(), VNamespace::SVG_NS.to_string());
    attrs.insert(
        "viewBox".to_string(),
        format!("0 0 {} {}", trim_float(w), trim_float(h)),
    );
    attrs.insert("data-widget".to_string(), "lottie".to_string());
    attrs.insert("data-lottie-frame".to_string(), frame_idx.to_string());
    attrs.insert("role".to_string(), "img".to_string());

    let svg_node = VNode::Element(VElement {
        tag: "svg".to_string(),
        ns: VNamespace::Svg,
        draki_id: None,
        key: None,
        attrs,
        input_value: None,
        input_checked: None,
        is_void: false,
        raw_html: None,
        handlers: VHandlerFlags::default(),
        children: build_lottie_frame_vnodes(spec, frame_idx),
    });
    serialize_vnodes_to_html(&[svg_node])
}

fn resolve_frame_shapes(spec: &WebLottieSpec, frame_idx: usize) -> Option<&'static [WebLottieShape]> {
    let &(shape_start, shape_len) = spec.frames.get(frame_idx)?;
    let shape_end = shape_start.checked_add(shape_len)?;
    spec.shapes.get(shape_start..shape_end)
}

fn build_shape_svg_path_d(spec: &WebLottieSpec, shape: &WebLottieShape) -> Option<String> {
    let op_end = shape.op_start.checked_add(shape.op_len)?;
    let ops = spec.ops.get(shape.op_start..op_end)?;
    let mut d = String::with_capacity(ops.len() * 12);
    let mut pi = shape.pt_start;
    let mut applied_ops = 0usize;

    for &op in ops {
        match op {
            0 => {
                let Some(end) = pi.checked_add(2) else {
                    break;
                };
                let Some(&[x, y]) = spec.pts.get(pi..end) else {
                    break;
                };
                if !x.is_finite() || !y.is_finite() {
                    break;
                }
                let _ = write!(d, "M{} {}", trim_float(x), trim_float(y));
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
                if !x.is_finite() || !y.is_finite() {
                    break;
                }
                let _ = write!(d, "L{} {}", trim_float(x), trim_float(y));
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
                if ![cx1, cy1, cx2, cy2, x, y].iter().all(|v| v.is_finite()) {
                    break;
                }
                let _ = write!(
                    d,
                    "C{} {} {} {} {} {}",
                    trim_float(cx1),
                    trim_float(cy1),
                    trim_float(cx2),
                    trim_float(cy2),
                    trim_float(x),
                    trim_float(y)
                );
                pi = end;
                applied_ops += 1;
            }
            3 => {
                d.push('Z');
                applied_ops += 1;
            }
            _ => {}
        }
    }

    if applied_ops == 0 { None } else { Some(d) }
}


#[cfg(test)]
mod tests {
    use super::*;

    static LOOP_SPEC: WebLottieSpec = WebLottieSpec {
        width: 8.0,
        height: 8.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    };

    #[test]
    fn tick_clamps_dt_and_wraps_looping_playhead() {
        let mut mgr = WebLottieManager::new();
        let program = WebLottieProgram::new("loop", &LOOP_SPEC);
        mgr.begin_render();
        assert_eq!(mgr.evaluate("loop", &program), 0);
        mgr.end_render();

        // A multi-second stall must not jump the playhead by more than MAX_TICK_DT_SECS.
        let _ = mgr.tick(5.0);
        mgr.begin_render();
        let frame = mgr.evaluate("loop", &program);
        mgr.end_render();
        assert_eq!(frame, 2, "5s tick is clamped to 0.25s");

        for _ in 0..3 {
            let _ = mgr.tick(0.25);
        }
        mgr.begin_render();
        let wrapped = mgr.evaluate("loop", &program);
        mgr.end_render();
        assert_eq!(wrapped, 0, "looping playhead wraps instead of drifting");
    }
}
