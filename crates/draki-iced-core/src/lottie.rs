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

#[derive(Debug)]
pub struct DrakiLottieState {
    accumulated_secs: f32,
    last_tick: Option<iced::time::Instant>,
    last_replay_epoch: u64,
    cached_frame: Option<usize>,
    cache: iced::widget::canvas::Cache,
}

impl Default for DrakiLottieState {
    fn default() -> Self {
        Self {
            accumulated_secs: 0.0,
            last_tick: None,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            cached_frame: None,
            cache: iced::widget::canvas::Cache::default(),
        }
    }
}

impl DrakiLottieProgram {
    pub fn resolve_frame(&self, elapsed_secs: f32) -> (usize, bool) {
        let spec = self.spec;
        if spec.timeline.is_empty() {
            return (0, false);
        }
        let raw_tick = (elapsed_secs * spec.fps * self.speed).max(0.0) as usize;
        if self.looping {
            (spec.timeline[raw_tick % spec.timeline.len()], true)
        } else {
            let last = spec.timeline.len() - 1;
            (spec.timeline[raw_tick.min(last)], raw_tick < last)
        }
    }

    pub fn effective_elapsed(&self, state: &DrakiLottieState) -> f32 {
        draki_runtime::anim_debug::anim_scrub_secs().unwrap_or(state.accumulated_secs)
    }

    fn tick(&self, state: &mut DrakiLottieState, now: iced::time::Instant) -> bool {
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        if replay_epoch != state.last_replay_epoch {
            state.last_replay_epoch = replay_epoch;
            state.accumulated_secs = 0.0;
            let scrubbed = draki_runtime::anim_debug::anim_scrub_secs();
            let paused = draki_runtime::anim_debug::is_anim_paused();
            state.last_tick = if self.playing && !paused && scrubbed.is_none() {
                Some(now)
            } else {
                None
            };
            let elapsed = scrubbed.unwrap_or(0.0);
            let (frame_idx, still_running) = self.resolve_frame(elapsed);
            state.cache.clear();
            state.cached_frame = Some(frame_idx);
            return self.playing && !paused && scrubbed.is_none() && still_running;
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
            let (frame_idx, _) = self.resolve_frame(state.accumulated_secs);
            if state.cached_frame != Some(frame_idx) {
                state.cache.clear();
                state.cached_frame = Some(frame_idx);
            }
            return false;
        }

        let scale = draki_runtime::anim_debug::anim_time_scale();
        if let Some(last) = state.last_tick {
            state.accumulated_secs += now.saturating_duration_since(last).as_secs_f32() * scale;
        }
        state.last_tick = Some(now);
        let (frame_idx, still_running) = self.resolve_frame(state.accumulated_secs);
        if state.cached_frame != Some(frame_idx) {
            state.cache.clear();
            state.cached_frame = Some(frame_idx);
        }
        still_running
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
        let (frame_idx, _) = self.resolve_frame(self.effective_elapsed(state));
        let geom = state.cache.draw(renderer, bounds.size(), |frame| {
            let spec = self.spec;
            if spec.timeline.is_empty() || spec.width <= 0.0 || spec.height <= 0.0 {
                return;
            }
            let (shape_start, shape_len) = spec.frames[frame_idx];
            let scale = (bounds.width / spec.width).min(bounds.height / spec.height);
            let ox = (bounds.width - spec.width * scale) * 0.5;
            let oy = (bounds.height - spec.height * scale) * 0.5;
            let pt = |x: f32, y: f32| iced::Point::new(ox + x * scale, oy + y * scale);
            for shape in &spec.shapes[shape_start..shape_start + shape_len] {
                let path = iced::widget::canvas::Path::new(|b| {
                    let mut pi = shape.pt_start;
                    for &op in &spec.ops[shape.op_start..shape.op_start + shape.op_len] {
                        match op {
                            0 => {
                                b.move_to(pt(spec.pts[pi], spec.pts[pi + 1]));
                                pi += 2;
                            }
                            1 => {
                                b.line_to(pt(spec.pts[pi], spec.pts[pi + 1]));
                                pi += 2;
                            }
                            2 => {
                                b.bezier_curve_to(
                                    pt(spec.pts[pi], spec.pts[pi + 1]),
                                    pt(spec.pts[pi + 2], spec.pts[pi + 3]),
                                    pt(spec.pts[pi + 4], spec.pts[pi + 5]),
                                );
                                pi += 6;
                            }
                            3 => b.close(),
                            _ => {}
                        }
                    }
                });
                if let Some(fill) = shape.fill {
                    frame.fill(&path, fill);
                }
                if let Some(stroke_col) = shape.stroke {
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
                            .with_width((shape.stroke_width * scale).max(0.5))
                            .with_line_cap(cap)
                            .with_line_join(join),
                    );
                }
            }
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
}
