//! Zero-JSON-runtime Iced 0.14 GPU Canvas player for compile-time baked Lottie assets.

#[derive(Debug, Clone, Copy)]
pub struct DrakiLottieShape {
    pub op_start: usize,
    pub op_len: usize,
    pub pt_start: usize,
    pub fill: Option<iced::Color>,
    pub stroke: Option<iced::Color>,
    pub stroke_width: f32,
    pub line_cap: u8,
    pub line_join: u8,
}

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
pub struct DrakiLottieProgram {
    pub spec: &'static DrakiLottieSpec,
    pub speed: f32,
    pub looping: bool,
    pub playing: bool,
}

const MAX_TICK_DT_SECS: f32 = 0.25;

#[derive(Debug)]
pub struct DrakiLottieState {
    accumulated_secs: f32,
    last_tick: Option<iced::time::Instant>,
    last_replay_epoch: u64,
    cached_frame: Option<usize>,
    spec_ptr: usize,
    cache: iced::widget::canvas::Cache,
}

impl Default for DrakiLottieState {
    fn default() -> Self {
        Self {
            accumulated_secs: 0.0,
            last_tick: None,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            cached_frame: None,
            spec_ptr: 0,
            cache: iced::widget::canvas::Cache::default(),
        }
    }
}

impl DrakiLottieProgram {
    pub fn resolve_frame(&self, elapsed_secs: f32) -> (usize, bool) {
        self.resolve_frame_with_speed(elapsed_secs, self.speed)
    }

    /// Resolves a playhead that already includes `dt * speed`, so speed is not applied again.
    fn resolve_baked_playhead(&self, playhead_secs: f32) -> (usize, bool) {
        self.resolve_frame_with_speed(playhead_secs, 1.0)
    }

    fn resolve_frame_with_speed(&self, elapsed_secs: f32, speed: f32) -> (usize, bool) {
        let spec = self.spec;
        let len = spec.timeline.len();
        if len == 0 {
            return (0, false);
        }
        let first = spec.timeline[0];
        if len <= 1
            || !spec.fps.is_finite()
            || spec.fps <= 0.0
            || !speed.is_finite()
            || speed <= 0.0
            || !elapsed_secs.is_finite()
        {
            return (first, false);
        }
        let elapsed = f64::from(elapsed_secs.max(0.0));
        let raw_tick_f = (elapsed * f64::from(spec.fps) * f64::from(speed)).floor();
        if !raw_tick_f.is_finite() || raw_tick_f < 0.0 {
            return (first, false);
        }
        if self.looping {
            let wrapped = (raw_tick_f % (len as f64)) as usize;
            let frame_idx = spec.timeline.get(wrapped).copied().unwrap_or(first);
            (frame_idx, true)
        } else {
            let last = len - 1;
            let raw_tick = if raw_tick_f >= last as f64 {
                last
            } else {
                raw_tick_f as usize
            };
            let frame_idx = spec.timeline.get(raw_tick).copied().unwrap_or(first);
            (frame_idx, raw_tick < last)
        }
    }

    pub fn effective_elapsed(&self, state: &DrakiLottieState) -> f32 {
        draki_runtime::anim_debug::anim_scrub_secs().unwrap_or(state.accumulated_secs)
    }

    fn invalidate_for_spec(&self, state: &mut DrakiLottieState) {
        let spec_ptr = std::ptr::from_ref(self.spec) as usize;
        if state.spec_ptr == spec_ptr {
            return;
        }
        state.spec_ptr = spec_ptr;
        state.accumulated_secs = 0.0;
        state.last_tick = None;
        state.cached_frame = None;
        state.cache.clear();
    }

    fn remember_frame(state: &mut DrakiLottieState, frame_idx: usize) {
        if state.cached_frame != Some(frame_idx) {
            state.cache.clear();
            state.cached_frame = Some(frame_idx);
        }
    }

    fn tick(&self, state: &mut DrakiLottieState, now: iced::time::Instant) -> bool {
        self.invalidate_for_spec(state);
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        if replay_epoch != state.last_replay_epoch {
            state.last_replay_epoch = replay_epoch;
            state.accumulated_secs = 0.0;
            let scrubbed = draki_runtime::anim_debug::anim_scrub_secs();
            let paused = draki_runtime::anim_debug::is_anim_paused();
            let elapsed = scrubbed.unwrap_or(0.0);
            let (frame_idx, still_running) = self.resolve_frame(elapsed);
            state.cache.clear();
            state.cached_frame = Some(frame_idx);
            let running = self.playing && !paused && scrubbed.is_none() && still_running;
            state.last_tick = if running { Some(now) } else { None };
            return running;
        }

        if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
            state.last_tick = None;
            let (frame_idx, _) = self.resolve_frame(scrub);
            if state.cached_frame != Some(frame_idx) {
                state.cache.clear();
                state.cached_frame = Some(frame_idx);
            }
            return false;
        }

        if !self.playing || draki_runtime::anim_debug::is_anim_paused() {
            state.last_tick = None;
            let (frame_idx, _) = self.resolve_baked_playhead(state.accumulated_secs);
            Self::remember_frame(state, frame_idx);
            return false;
        }

        let speed = if self.speed.is_finite() && self.speed > 0.0 {
            self.speed
        } else {
            0.0
        };
        let fps_ok = self.spec.fps.is_finite() && self.spec.fps > 0.0;
        if !fps_ok || self.spec.timeline.len() <= 1 {
            state.last_tick = None;
            let (frame_idx, _) = self.resolve_frame(0.0);
            Self::remember_frame(state, frame_idx);
            return false;
        }
        if speed == 0.0 {
            state.last_tick = None;
            let (frame_idx, _) = self.resolve_baked_playhead(state.accumulated_secs);
            Self::remember_frame(state, frame_idx);
            return false;
        }

        let scale = draki_runtime::anim_debug::anim_time_scale();
        let scale = if scale.is_finite() && scale >= 0.0 {
            scale
        } else {
            0.0
        };
        if let Some(last) = state.last_tick {
            let dt = now.saturating_duration_since(last).as_secs_f32();
            let dt = if dt.is_finite() {
                dt.clamp(0.0, MAX_TICK_DT_SECS)
            } else {
                0.0
            };
            state.accumulated_secs += dt * scale * speed;
            if !state.accumulated_secs.is_finite() {
                state.accumulated_secs = 0.0;
            } else if self.looping {
                let duration = self.spec.timeline.len() as f32 / self.spec.fps;
                if duration.is_finite() && duration > 0.0 {
                    state.accumulated_secs = state.accumulated_secs.rem_euclid(duration);
                }
            }
        }
        let (frame_idx, still_running) = self.resolve_baked_playhead(state.accumulated_secs);
        Self::remember_frame(state, frame_idx);
        if still_running {
            state.last_tick = Some(now);
        }
        still_running
    }
}

fn compute_lottie_viewport(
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

fn resolve_frame_shapes(
    spec: &DrakiLottieSpec,
    frame_idx: usize,
) -> Option<&'static [DrakiLottieShape]> {
    let &(shape_start, shape_len) = spec.frames.get(frame_idx)?;
    let shape_end = shape_start.checked_add(shape_len)?;
    spec.shapes.get(shape_start..shape_end)
}

fn build_shape_path(
    spec: &DrakiLottieSpec,
    shape: &DrakiLottieShape,
    ox: f32,
    oy: f32,
    scale: f32,
) -> Option<(iced::widget::canvas::Path, usize)> {
    if !ox.is_finite() || !oy.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let op_end = shape.op_start.checked_add(shape.op_len)?;
    let ops = spec.ops.get(shape.op_start..op_end)?;
    let transform_pt = |x: f32, y: f32| -> Option<iced::Point> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let tx = ox + x * scale;
        let ty = oy + y * scale;
        if !tx.is_finite() || !ty.is_finite() {
            return None;
        }
        Some(iced::Point::new(tx, ty))
    };

    let mut applied_ops = 0usize;
    let path = iced::widget::canvas::Path::new(|b| {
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
                    let Some(p) = transform_pt(x, y) else {
                        break;
                    };
                    b.move_to(p);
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
                    let Some(p) = transform_pt(x, y) else {
                        break;
                    };
                    b.line_to(p);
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
                        transform_pt(cx1, cy1),
                        transform_pt(cx2, cy2),
                        transform_pt(x, y),
                    ) else {
                        break;
                    };
                    b.bezier_curve_to(c1, c2, to);
                    pi = end;
                    applied_ops += 1;
                }
                3 => {
                    b.close();
                    applied_ops += 1;
                }
                _ => {}
            }
        }
    });

    Some((path, applied_ops))
}

fn paint_lottie_frame(
    frame: &mut iced::widget::canvas::Frame,
    spec: &DrakiLottieSpec,
    frame_idx: usize,
    bounds: iced::Rectangle,
) {
    if spec.timeline.is_empty() {
        return;
    }
    let Some((ox, oy, scale)) =
        compute_lottie_viewport(spec.width, spec.height, bounds.width, bounds.height)
    else {
        return;
    };
    let Some(shapes) = resolve_frame_shapes(spec, frame_idx) else {
        return;
    };
    for shape in shapes {
        let Some((path, applied_ops)) = build_shape_path(spec, shape, ox, oy, scale) else {
            continue;
        };
        if applied_ops == 0 {
            continue;
        }
        if let Some(fill) = shape.fill {
            frame.fill(&path, fill);
        }
        if let Some(stroke_col) = shape.stroke
            && shape.stroke_width.is_finite()
            && shape.stroke_width >= 0.0
        {
            let scaled_width = shape.stroke_width * scale;
            if scaled_width.is_finite() {
                let cap = match shape.line_cap {
                    1 => iced::widget::canvas::LineCap::Round,
                    2 => iced::widget::canvas::LineCap::Square,
                    _ => iced::widget::canvas::LineCap::Butt,
                };
                let join = match shape.line_join {
                    1 => iced::widget::canvas::LineJoin::Round,
                    2 => iced::widget::canvas::LineJoin::Bevel,
                    _ => iced::widget::canvas::LineJoin::Miter,
                };
                frame.stroke(
                    &path,
                    iced::widget::canvas::Stroke::default()
                        .with_color(stroke_col)
                        .with_width(scaled_width.max(0.5))
                        .with_line_cap(cap)
                        .with_line_join(join),
                );
            }
        }
    }
}

impl<Message> iced::widget::canvas::Program<Message> for DrakiLottieProgram {
    type State = DrakiLottieState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::widget::canvas::Event,
        _bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        if let iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(now)) =
            event
            && self.tick(state, *now)
        {
            return Some(iced::widget::canvas::Action::request_redraw());
        }
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let (frame_idx, _) = if draki_runtime::anim_debug::anim_scrub_secs().is_some() {
            self.resolve_frame(self.effective_elapsed(state))
        } else {
            self.resolve_baked_playhead(state.accumulated_secs)
        };
        let geom = state.cache.draw(renderer, bounds.size(), |frame| {
            paint_lottie_frame(frame, self.spec, frame_idx, bounds);
        });
        vec![geom]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0), (0, 0), (0, 0)],
        timeline: &[2, 0, 1],
    };

    const ALT_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 80.0,
        height: 60.0,
        fps: 20.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[(0, 0), (0, 0)],
        timeline: &[1, 0],
    };

    const EMPTY_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 10.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &[],
    };

    const VALID_SHAPE: DrakiLottieShape = DrakiLottieShape {
        op_start: 0,
        op_len: 4,
        pt_start: 0,
        fill: Some(iced::Color::WHITE),
        stroke: Some(iced::Color::BLACK),
        stroke_width: 2.0,
        line_cap: 1,
        line_join: 1,
    };

    const VALID_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        // MoveTo, LineTo, CubicTo, Close
        ops: &[0, 1, 2, 3],
        pts: &[0.0, 0.0, 10.0, 0.0, 15.0, 5.0, 20.0, 10.0, 25.0, 20.0],
        shapes: &[VALID_SHAPE],
        frames: &[(0, 1)],
        timeline: &[0],
    };

    const EMPTY_FRAMES_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[],
        pts: &[],
        shapes: &[],
        frames: &[],
        timeline: &[0],
    };

    const OUT_OF_RANGE_SHAPES_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        ops: &[0],
        pts: &[1.0, 2.0],
        shapes: &[VALID_SHAPE],
        frames: &[(0, 5), (usize::MAX, 2)],
        timeline: &[0, 1],
    };

    const TRUNCATED_OPS_AND_PTS_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        // Trailing Close(3) after every truncated op proves the decoder `break`s rather than `continue`s:
        // [0..2]: MoveTo(0), Close(3)                  -> shape 1 (pt_start = 10 -> 1 float left)
        // [2..5]: MoveTo(0), LineTo(1), Close(3)       -> shape 2 (pt_start = 8  -> 3 floats left)
        // [5..8]: MoveTo(0), CubicTo(2), Close(3)      -> shape 3 (pt_start = 4  -> 7 floats left)
        // [8..10]: Unknown(99), Close(3)               -> shape 4 (unknown op ignored, Close applies)
        ops: &[0, 3, 0, 1, 3, 0, 2, 3, 99, 3],
        pts: &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0],
        shapes: &[
            DrakiLottieShape {
                op_start: 8,
                op_len: 10, // out-of-bounds op slice
                pt_start: 0,
                fill: Some(iced::Color::WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 0,
                op_len: 2,
                pt_start: 10, // 1 float remains -> MoveTo truncated before trailing Close
                fill: Some(iced::Color::WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 2,
                op_len: 3,
                pt_start: 8, // 3 floats remain -> MoveTo consumes 2, LineTo truncated before Close
                fill: Some(iced::Color::WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 5,
                op_len: 3,
                pt_start: 4, // 7 floats remain -> MoveTo consumes 2, CubicTo truncated before Close
                fill: Some(iced::Color::WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
            DrakiLottieShape {
                op_start: 8,
                op_len: 2,
                pt_start: 0, // Unknown(99) skipped, Close(3) applied
                fill: Some(iced::Color::WHITE),
                stroke: None,
                stroke_width: 0.0,
                line_cap: 0,
                line_join: 0,
            },
        ],
        frames: &[(0, 5)],
        timeline: &[0],
    };

    const NON_FINITE_PTS_SPEC: DrakiLottieSpec = DrakiLottieSpec {
        width: 100.0,
        height: 100.0,
        fps: 24.0,
        // [0..2]: MoveTo, Close
        // [2..5]: MoveTo, LineTo, Close
        // [5..8]: MoveTo, CubicTo, Close
        ops: &[0, 3, 0, 1, 3, 0, 2, 3],
        pts: &[
            f32::NAN,
            0.0, // shape 0: MoveTo NaN
            f32::INFINITY,
            0.0, // shape 1: MoveTo Inf
            1.0,
            2.0,
            f32::MAX,
            0.0, // shape 2: MoveTo ok, LineTo overflows when scale = 2.0
            1.0,
            2.0,
            3.0,
            4.0,
            5.0,
            f32::NEG_INFINITY,
            7.0,
            8.0, // shape 3: MoveTo ok, CubicTo has -Inf control point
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
    fn resolve_frame_handles_non_identity_timeline_empty_and_clamping() {
        let empty = DrakiLottieProgram {
            spec: &EMPTY_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        assert_eq!(empty.resolve_frame(0.5), (0, false));

        let looping = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        assert_eq!(looping.resolve_frame(-0.5), (2, true));
        assert_eq!(looping.resolve_frame(0.0), (2, true));
        assert_eq!(looping.resolve_frame(0.15), (0, true));
        assert_eq!(looping.resolve_frame(0.4), (0, true));

        let once = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 2.0,
            looping: false,
            playing: true,
        };
        assert_eq!(once.resolve_frame(0.0), (2, true));
        assert_eq!(once.resolve_frame(0.05), (0, true));
        assert_eq!(once.resolve_frame(0.1), (1, false));
        assert_eq!(once.resolve_frame(0.5), (1, false));
    }

    #[test]
    fn lottie_tick_obeys_anim_debug_pause_scale_scrub_and_replay() {
        use std::time::Duration;

        let _guard = crate::test_support::AnimDebugGuard::lock();
        let prog = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: false,
            playing: true,
        };
        let t0 = iced::time::Instant::now();
        let mut state = DrakiLottieState::default();

        // 0.5x scale: 200ms wall time -> 100ms effective -> tick 1 (frame 0).
        draki_runtime::anim_debug::set_anim_time_scale(0.5);
        assert!(prog.tick(&mut state, t0));
        assert_eq!(state.cached_frame, Some(2));
        assert!(prog.tick(&mut state, t0 + Duration::from_millis(200)));
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);
        assert_eq!(state.cached_frame, Some(0));

        // Pause freezes accumulated_secs.
        draki_runtime::anim_debug::set_anim_paused(true);
        assert!(!prog.tick(&mut state, t0 + Duration::from_millis(1200)));
        assert!((state.accumulated_secs - 0.1).abs() < 1e-4);
        assert_eq!(state.cached_frame, Some(0));

        // Scrub resolves deterministic frame at t = 0.25s (tick 2 -> frame 1).
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.25));
        assert!(!prog.tick(&mut state, t0 + Duration::from_millis(1300)));
        assert_eq!(state.cached_frame, Some(1));
        assert_eq!(prog.resolve_frame(prog.effective_elapsed(&state)).0, 1);

        // Clear scrub, unpause, finish playback, then trigger replay.
        draki_runtime::anim_debug::set_anim_scrub_secs(None);
        draki_runtime::anim_debug::set_anim_paused(false);
        draki_runtime::anim_debug::set_anim_time_scale(1.0);
        assert!(prog.tick(&mut state, t0 + Duration::from_millis(1400)));
        assert!(!prog.tick(&mut state, t0 + Duration::from_millis(1800)));
        assert_eq!(state.cached_frame, Some(1));

        draki_runtime::anim_debug::trigger_anim_replay();
        assert!(prog.tick(&mut state, t0 + Duration::from_millis(1900)));
        assert!((state.accumulated_secs - 0.0).abs() < 1e-5);
        assert_eq!(state.cached_frame, Some(2));
    }

    #[test]
    fn static_and_invalid_lottie_does_not_keep_running_and_speed_is_incremental() {
        let still = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        // timeline length 1 must not request continuous redraws.
        const SINGLE: DrakiLottieSpec = DrakiLottieSpec {
            width: 64.0,
            height: 64.0,
            fps: 24.0,
            ops: &[],
            pts: &[],
            shapes: &[],
            frames: &[(0, 0)],
            timeline: &[0],
        };
        let single_prog = DrakiLottieProgram {
            spec: &SINGLE,
            ..still
        };
        assert_eq!(single_prog.resolve_frame(1.0), (0, false));
        for bad_speed in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let bad = DrakiLottieProgram {
                speed: bad_speed,
                ..still
            };
            assert!(!bad.resolve_frame(0.4).1, "{bad_speed}");
        }
        const BAD_FPS: DrakiLottieSpec = DrakiLottieSpec {
            fps: 0.0,
            ..SAMPLE_SPEC
        };
        let bad_fps_prog = DrakiLottieProgram {
            spec: &BAD_FPS,
            ..still
        };
        assert!(!bad_fps_prog.resolve_frame(0.4).1);

        let _guard = crate::test_support::AnimDebugGuard::lock();
        draki_runtime::anim_debug::reset_anim_debug();
        let t0 = iced::time::Instant::now();
        let mut state = DrakiLottieState::default();
        let slow = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        assert!(slow.tick(&mut state, t0));
        assert!(slow.tick(&mut state, t0 + std::time::Duration::from_millis(50)));
        assert!((state.accumulated_secs - 0.05).abs() < 1e-3);
        let fast = DrakiLottieProgram { speed: 2.0, ..slow };
        assert!(fast.tick(&mut state, t0 + std::time::Duration::from_millis(100)));
        assert!(
            (state.accumulated_secs - 0.15).abs() < 1e-3,
            "speed change must not rescale history, got {}",
            state.accumulated_secs
        );
        let swapped = DrakiLottieProgram {
            spec: &ALT_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        assert!(swapped.tick(&mut state, t0 + std::time::Duration::from_millis(120)));
        assert!(state.accumulated_secs.abs() < 1e-5);
        assert_eq!(state.cached_frame, Some(1));
        assert!(state.last_tick.is_some());
        let finished = DrakiLottieProgram {
            spec: &SAMPLE_SPEC,
            speed: 1.0,
            looping: false,
            playing: true,
        };
        let mut done = DrakiLottieState::default();
        assert!(finished.tick(&mut done, t0));
        let before = done.last_tick;
        assert!(!finished.tick(&mut done, t0 + std::time::Duration::from_millis(500)));
        assert_eq!(done.last_tick, before);
    }

    #[test]
    fn bounds_safe_lottie_decoding_handles_empty_out_of_range_truncated_and_valid_specs() {
        // Empty frames or out-of-range frame indices must return None without panicking.
        assert!(resolve_frame_shapes(&EMPTY_FRAMES_SPEC, 0).is_none());
        assert!(resolve_frame_shapes(&VALID_SPEC, 99).is_none());

        // Out-of-range and overflowing shape slices must return None without panicking.
        assert!(resolve_frame_shapes(&OUT_OF_RANGE_SHAPES_SPEC, 0).is_none());
        assert!(resolve_frame_shapes(&OUT_OF_RANGE_SHAPES_SPEC, 1).is_none());

        // Valid spec resolves its shape and applies all 4 ops (MoveTo, LineTo, CubicTo, Close).
        let valid_shapes = resolve_frame_shapes(&VALID_SPEC, 0).expect("valid frame shapes");
        assert_eq!(valid_shapes.len(), 1);
        let (_, valid_ops) =
            build_shape_path(&VALID_SPEC, &valid_shapes[0], 0.0, 0.0, 1.0).expect("valid path");
        assert_eq!(valid_ops, 4);

        // Truncated ops & pts gracefully skip or `break` before trailing Close(3).
        let bad_shapes =
            resolve_frame_shapes(&TRUNCATED_OPS_AND_PTS_SPEC, 0).expect("truncated frame shapes");
        assert_eq!(bad_shapes.len(), 5);

        // Shape 0: op slice out-of-bounds -> None.
        assert!(
            build_shape_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[0], 0.0, 0.0, 1.0).is_none()
        );

        // Shape 1: MoveTo with 1 float remaining -> breaks before Close -> 0 ops.
        let (_, move_ops) =
            build_shape_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[1], 0.0, 0.0, 1.0)
                .expect("move truncated path");
        assert_eq!(move_ops, 0);

        // Shape 2: MoveTo succeeds, LineTo truncated -> breaks before Close -> 1 op.
        let (_, line_ops) =
            build_shape_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[2], 0.0, 0.0, 1.0)
                .expect("line truncated path");
        assert_eq!(line_ops, 1);

        // Shape 3: MoveTo succeeds, CubicTo truncated with 5 floats -> breaks before Close -> 1 op.
        let (_, cubic_ops) =
            build_shape_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[3], 0.0, 0.0, 1.0)
                .expect("cubic truncated path");
        assert_eq!(cubic_ops, 1);

        // Shape 4: Unknown opcode 99 is skipped and trailing Close(3) still applies -> 1 op.
        let (_, unknown_ops) =
            build_shape_path(&TRUNCATED_OPS_AND_PTS_SPEC, &bad_shapes[4], 0.0, 0.0, 1.0)
                .expect("unknown op path");
        assert_eq!(unknown_ops, 1);

        // Overflowing op_start returns None.
        let op_overflow_shape = DrakiLottieShape {
            op_start: usize::MAX,
            op_len: 1,
            pt_start: 0,
            ..VALID_SHAPE
        };
        assert!(build_shape_path(&VALID_SPEC, &op_overflow_shape, 0.0, 0.0, 1.0).is_none());

        // Overflowing pt_start on MoveTo and near-usize::MAX CubicTo both break before Close.
        let move_overflow_shape = DrakiLottieShape {
            op_start: 0,
            op_len: 2, // MoveTo, Close
            pt_start: usize::MAX,
            ..VALID_SHAPE
        };
        let (_, move_overflow_ops) = build_shape_path(
            &TRUNCATED_OPS_AND_PTS_SPEC,
            &move_overflow_shape,
            0.0,
            0.0,
            1.0,
        )
        .expect("move overflow path");
        assert_eq!(move_overflow_ops, 0);

        let cubic_overflow_shape = DrakiLottieShape {
            op_start: 6,
            op_len: 2, // CubicTo, Close
            pt_start: usize::MAX - 3,
            ..VALID_SHAPE
        };
        let (_, cubic_overflow_ops) = build_shape_path(
            &TRUNCATED_OPS_AND_PTS_SPEC,
            &cubic_overflow_shape,
            0.0,
            0.0,
            1.0,
        )
        .expect("cubic overflow path");
        assert_eq!(cubic_overflow_ops, 0);

        // Non-finite points and transformed coordinate overflow break before trailing Close.
        let nf_shapes =
            resolve_frame_shapes(&NON_FINITE_PTS_SPEC, 0).expect("non-finite frame shapes");
        assert_eq!(
            build_shape_path(&NON_FINITE_PTS_SPEC, &nf_shapes[0], 0.0, 0.0, 1.0)
                .expect("nan move")
                .1,
            0
        );
        assert_eq!(
            build_shape_path(&NON_FINITE_PTS_SPEC, &nf_shapes[1], 0.0, 0.0, 1.0)
                .expect("inf move")
                .1,
            0
        );
        assert_eq!(
            build_shape_path(&NON_FINITE_PTS_SPEC, &nf_shapes[2], 0.0, 0.0, 2.0)
                .expect("overflow transform")
                .1,
            1
        );
        assert_eq!(
            build_shape_path(&NON_FINITE_PTS_SPEC, &nf_shapes[3], 0.0, 0.0, 1.0)
                .expect("neg inf cubic")
                .1,
            1
        );

        // Non-finite or non-positive viewport arguments reject path building cleanly.
        assert!(build_shape_path(&VALID_SPEC, &VALID_SHAPE, f32::NAN, 0.0, 1.0).is_none());
        assert!(build_shape_path(&VALID_SPEC, &VALID_SHAPE, 0.0, f32::INFINITY, 1.0).is_none());
        assert!(build_shape_path(&VALID_SPEC, &VALID_SHAPE, 0.0, 0.0, 0.0).is_none());
        assert!(build_shape_path(&VALID_SPEC, &VALID_SHAPE, 0.0, 0.0, -1.0).is_none());
        assert!(build_shape_path(&VALID_SPEC, &VALID_SHAPE, 0.0, 0.0, f32::INFINITY).is_none());

        // Viewport calculation handles valid centering and rejects zero/negative/non-finite/overflowing inputs.
        assert_eq!(
            compute_lottie_viewport(100.0, 100.0, 200.0, 100.0),
            Some((50.0, 0.0, 1.0))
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
    fn speed_zero_holds_accumulated_playhead_instead_of_resetting_to_frame_zero() {
        const TWO_FRAME_SPEC: DrakiLottieSpec = DrakiLottieSpec {
            width: 100.0,
            height: 100.0,
            fps: 10.0,
            ops: &[0, 1, 2, 3],
            pts: &[0.0, 0.0, 10.0, 0.0, 15.0, 5.0, 20.0, 10.0, 25.0, 20.0],
            shapes: &[VALID_SHAPE],
            frames: &[(0, 1), (0, 1)],
            timeline: &[0, 1],
        };

        let _guard = crate::test_support::AnimDebugGuard::lock();
        let mut state = DrakiLottieState::default();
        let t0 = iced::time::Instant::now();

        let running_prog = DrakiLottieProgram {
            spec: &TWO_FRAME_SPEC,
            speed: 1.0,
            looping: true,
            playing: true,
        };
        // Advance playhead ~120ms at 10 fps -> frame 1.
        assert!(running_prog.tick(&mut state, t0));
        assert!(running_prog.tick(&mut state, t0 + std::time::Duration::from_millis(120)));
        assert!(state.accumulated_secs > 0.05);
        let (frame_before_zero, _) = running_prog.resolve_baked_playhead(state.accumulated_secs);
        assert_eq!(frame_before_zero, 1);

        // Setting speed == 0.0 must preserve `accumulated_secs` and stay on frame 1.
        let zero_speed_prog = DrakiLottieProgram {
            spec: &TWO_FRAME_SPEC,
            speed: 0.0,
            looping: true,
            playing: true,
        };
        assert!(!zero_speed_prog.tick(&mut state, t0 + std::time::Duration::from_millis(200)));
        assert_eq!(state.cached_frame, Some(1));
        assert!(state.accumulated_secs > 0.05);
    }
}
