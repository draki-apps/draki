//! Engine-agnostic animation controller state machine driving both Iced and GPUI adapters.

use std::sync::atomic::{AtomicBool, Ordering};

/// Upper bound on a single frame delta so a hitch cannot skip an entire tween.
const MAX_FRAME_DT: f32 = 1.0;

static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

/// Returns `true` when global `prefers-reduced-motion` immediate settling is enabled.
#[inline]
pub fn is_reduced_motion() -> bool {
    REDUCED_MOTION.load(Ordering::Acquire)
}

/// Enables or disables process-wide `prefers-reduced-motion` immediate settling.
#[inline]
pub fn set_reduced_motion(enabled: bool) {
    REDUCED_MOTION.store(enabled, Ordering::Release);
}

use crate::curve::{LINEAR_CURVE, sample_curve, sample_track};
use crate::layout::{LayoutDelta, LayoutRect, LayoutTracker};
use crate::pose::{MotionPose, MotionVelocity};
use crate::spring::SpringParams;

/// Selects how transitions interpolate between poses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransitionDriver {
    /// Fixed-duration eased interpolation sampled from a 65-point curve LUT.
    Tween {
        duration: f32,
        curve: &'static [f32; 65],
    },
    /// Real-time physics spring preserving velocity across mid-flight interruptions.
    Spring(SpringParams),
}

impl Default for TransitionDriver {
    fn default() -> Self {
        Self::Tween {
            duration: 0.35,
            curve: &LINEAR_CURVE,
        }
    }
}

/// Complete declarative configuration for a `<Motion>` node.
#[derive(Debug, Clone, Copy)]
pub struct MotionConfig {
    pub initial: MotionPose,
    pub animate: MotionPose,
    pub exit: Option<MotionPose>,
    pub while_hover: Option<MotionPose>,
    pub while_tap: Option<MotionPose>,
    pub driver: TransitionDriver,
    pub delay: f32,
    /// `0` = play once, `N > 0` = repeat `N` additional times, `-1` = repeat forever.
    pub repeat: i32,
    pub reverse: bool,
    /// Clip overflowing child content (automatically enabled when animating `width`/`height`).
    pub clip: bool,
    /// When `true`, collapses/unmounts the child once the `exit` transition settles.
    pub unmount_on_exit: bool,
    /// Start directly settled at `animate` when mounted with `active_when == true`, while
    /// preserving `initial`/`exit` for subsequent interactive open/close transitions.
    pub skip_initial_enter: bool,
    /// Optional 65-sample baked keyframe pose track.
    pub keyframes: Option<&'static [MotionPose; 65]>,
    /// Enable FLIP layout animation when element bounds change across frames.
    pub layout: bool,
    /// Optional shared-element FLIP identifier.
    pub layout_id: Option<&'static str>,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            initial: MotionPose::IDENTITY,
            animate: MotionPose::IDENTITY,
            exit: None,
            while_hover: None,
            while_tap: None,
            driver: TransitionDriver::default(),
            delay: 0.0,
            repeat: 0,
            reverse: false,
            clip: false,
            unmount_on_exit: false,
            skip_initial_enter: false,
            keyframes: None,
            layout: false,
            layout_id: None,
        }
    }
}

impl MotionConfig {
    /// Returns the inactive/exit target pose (`exit` if provided, otherwise `initial`).
    #[inline]
    pub fn inactive_pose(self) -> MotionPose {
        self.exit.unwrap_or(self.initial)
    }

    /// Returns `true` if this motion should clip child overflow.
    #[inline]
    pub fn should_clip(self) -> bool {
        self.clip
            || self.initial.has_layout_size()
            || self.animate.has_layout_size()
            || self.exit.is_some_and(MotionPose::has_layout_size)
    }

    /// Returns the spring used for FLIP layout transitions.
    #[inline]
    pub fn layout_spring(self) -> SpringParams {
        match self.driver {
            TransitionDriver::Spring(s) => s,
            TransitionDriver::Tween { .. } => SpringParams::SIDEBAR,
        }
    }
}

/// Lifecycle phase of a [`MotionController`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionPhase {
    Entering,
    Active,
    Interactive,
    Exiting,
    Exited,
}

/// Stateful, engine-agnostic animation controller.
///
/// Rendering adapters (`draki-iced-core::motion`, `draki-gpui-core::motion`) store this inside
/// their per-widget tree state, feed pointer/visibility events + frame `dt`, and read back
/// [`MotionController::current_pose`] + [`MotionController::layout_delta`].
#[derive(Debug, Clone)]
pub struct MotionController {
    from: MotionPose,
    to: MotionPose,
    current: MotionPose,
    velocity: MotionVelocity,
    accumulated_secs: f32,
    delay: f32,
    completed_repeats: i32,
    last_replay_epoch: u64,
    last_scrub: Option<f32>,
    hovered: bool,
    pressed: bool,
    active_when: bool,
    animating: bool,
    interactive_override: bool,
    suppress_finite_repeat: bool,
    use_keyframes: bool,
    reduced_motion: bool,
    phase: MotionPhase,
    layout_tracker: LayoutTracker,
}

impl MotionController {
    /// Constructs a new controller synchronized with the initial `active_when` state.
    pub fn new(config: MotionConfig, active_when: bool) -> Self {
        let reduced = is_reduced_motion();
        let (start_pose, target_pose, phase) = if active_when {
            if config.skip_initial_enter || reduced {
                (config.animate, config.animate, MotionPhase::Active)
            } else {
                (config.initial, config.animate, MotionPhase::Entering)
            }
        } else {
            // Start already collapsed/inactive on initial mount when `when={false}` so
            // hidden sidebars/modals don't flash open on first paint.
            let inactive = config.inactive_pose();
            (inactive, inactive, MotionPhase::Exited)
        };
        let use_keyframes = config.keyframes.is_some() && active_when && !reduced;
        let animating = !reduced
            && (!start_pose.approx_eq(target_pose)
                || (active_when && config.repeat != 0)
                || use_keyframes);
        let initial_current = if animating { start_pose } else { target_pose };
        let resolved_phase = if !active_when {
            MotionPhase::Exited
        } else if animating {
            phase
        } else {
            MotionPhase::Active
        };

        let mut ctrl = Self {
            from: start_pose,
            to: target_pose,
            current: initial_current,
            velocity: MotionVelocity::ZERO,
            accumulated_secs: 0.0,
            delay: if active_when && !reduced {
                sanitize_delay(config.delay)
            } else {
                0.0
            },
            completed_repeats: 0,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            last_scrub: None,
            hovered: false,
            pressed: false,
            active_when,
            animating,
            interactive_override: false,
            suppress_finite_repeat: false,
            use_keyframes,
            reduced_motion: false,
            phase: resolved_phase,
            layout_tracker: LayoutTracker::new(),
        };

        if reduced {
            ctrl.snap_to_settled(config);
        }

        if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
            let (pose, _) = ctrl.evaluate_elapsed(config, scrub);
            ctrl.current = pose;
            ctrl.last_scrub = Some(scrub);
        }
        ctrl
    }

    /// Returns `true` when either per-controller or global reduced motion is active.
    #[inline]
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion || is_reduced_motion()
    }

    /// Overrides per-controller reduced motion; immediately settles any active transition when enabled.
    pub fn set_reduced_motion(&mut self, config: MotionConfig, reduced: bool) -> bool {
        self.reduced_motion = reduced;
        if self.reduced_motion() && (self.animating || self.layout_tracker.is_animating()) {
            self.snap_to_settled(config);
            return true;
        }
        false
    }

    /// Returns the current interpolated pose (without FLIP layout delta).
    #[inline]
    pub fn current_pose(&self) -> MotionPose {
        self.current
    }

    /// Returns the current per-channel physics velocity.
    #[inline]
    pub fn velocity(&self) -> MotionVelocity {
        self.velocity
    }

    /// Returns the current lifecycle phase.
    #[inline]
    pub fn phase(&self) -> MotionPhase {
        self.phase
    }

    /// Returns `true` if either the primary pose or FLIP layout spring is still animating
    /// (and playback is neither paused nor scrubbed via DevTools `anim_debug`).
    #[inline]
    pub fn is_animating(&self) -> bool {
        if draki_runtime::anim_debug::is_anim_paused()
            || draki_runtime::anim_debug::anim_scrub_secs().is_some()
        {
            return false;
        }
        self.animating || self.layout_tracker.is_animating()
    }

    /// Returns `false` when `unmount_on_exit` is enabled and the exit transition has finished.
    #[inline]
    pub fn is_mounted(&self, config: MotionConfig) -> bool {
        !(config.unmount_on_exit && self.phase == MotionPhase::Exited)
    }

    /// Returns `false` when unmounted, or while a dismissing/hidden motion (`unmount_on_exit`
    /// or a collapsed/invisible `inactive_pose`) is exiting or exited so closing panels/modals
    /// do not capture pointer hits. Persistent collapsed states (e.g., a 48px icon rail with
    /// `unmount_on_exit = false` and visible `inactive_pose`) remain interactive.
    #[inline]
    pub fn is_interactive(&self, config: MotionConfig) -> bool {
        if !self.is_mounted(config) {
            return false;
        }
        if matches!(self.phase, MotionPhase::Exiting | MotionPhase::Exited)
            && (config.unmount_on_exit || config.inactive_pose().is_collapsed_or_hidden())
        {
            return false;
        }
        true
    }

    /// Returns the active FLIP layout inverse transform delta.
    #[inline]
    pub fn layout_delta(&self) -> LayoutDelta {
        self.layout_tracker.delta()
    }

    /// Records the widget's latest layout rectangle when `config.layout` or `config.layout_id` is set.
    pub fn observe_layout(&mut self, config: MotionConfig, rect: LayoutRect) -> bool {
        if !config.layout && config.layout_id.is_none() {
            return false;
        }
        self.layout_tracker.observe(rect, config.layout_id)
    }

    /// Synchronizes `when` visibility/state condition; returns `true` if a redraw is needed.
    pub fn set_active_when(&mut self, config: MotionConfig, active_when: bool) -> bool {
        if self.active_when == active_when {
            return false;
        }
        self.active_when = active_when;
        if !active_when {
            self.hovered = false;
            self.pressed = false;
        }
        self.retarget(config)
    }

    /// Updates pointer hover state; returns `true` if target changed and redraw is needed.
    pub fn set_hovered(&mut self, config: MotionConfig, hovered: bool) -> bool {
        if !self.is_interactive(config) && hovered {
            return false;
        }
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        if !hovered {
            self.pressed = false;
        }
        self.retarget(config)
    }

    /// Updates pointer press state; returns `true` if target changed and redraw is needed.
    pub fn set_pressed(&mut self, config: MotionConfig, pressed: bool) -> bool {
        if !self.is_interactive(config) && pressed {
            return false;
        }
        if self.pressed == pressed {
            return false;
        }
        self.pressed = pressed;
        self.retarget(config)
    }

    /// Clears both hover and press state (e.g., cursor left window).
    pub fn clear_pointer(&mut self, config: MotionConfig) -> bool {
        if !self.hovered && !self.pressed {
            return false;
        }
        self.hovered = false;
        self.pressed = false;
        self.retarget(config)
    }

    /// Retargets the active animation smoothly.
    ///
    /// For [`TransitionDriver::Spring`], `self.current` and `self.velocity` are **preserved**
    /// intact so rapid mid-flight interruptions turn around with continuous physical momentum.
    pub fn retarget(&mut self, config: MotionConfig) -> bool {
        let base_target = if self.active_when {
            config.animate
        } else {
            config.inactive_pose()
        };
        let interactive_target = if self.active_when {
            self.pressed
                .then_some(config.while_tap)
                .flatten()
                .or_else(|| self.hovered.then_some(config.while_hover).flatten())
        } else {
            None
        };

        let (next_target, is_interactive) = match interactive_target {
            Some(target) => (target, true),
            None => (base_target, false),
        };

        let was_interactive = self.interactive_override;
        self.interactive_override = is_interactive;
        if is_interactive {
            self.use_keyframes = false;
        } else if was_interactive {
            self.suppress_finite_repeat = true;
            if self.active_when && config.keyframes.is_some() {
                self.use_keyframes = true;
            }
        } else if self.active_when && config.keyframes.is_some() {
            self.use_keyframes = true;
        } else if !self.active_when {
            self.use_keyframes = false;
            self.suppress_finite_repeat = false;
        }

        if self.reduced_motion() {
            let target_phase = self.settled_phase();
            let changed = !self.current.approx_eq(next_target)
                || !self.to.approx_eq(next_target)
                || self.phase != target_phase
                || self.animating
                || self.layout_tracker.is_animating();
            self.from = next_target;
            self.to = next_target;
            self.current = next_target;
            self.velocity = MotionVelocity::ZERO;
            self.accumulated_secs = 0.0;
            self.delay = 0.0;
            self.completed_repeats = 0;
            self.last_scrub = None;
            self.animating = false;
            self.use_keyframes = false;
            self.phase = target_phase;
            self.layout_tracker.snap_to_identity();
            return changed;
        }

        if !self.to.approx_eq(next_target) {
            // If reopening from Exited with distinct `initial` vs `exit`, start from `initial`
            // only if not already mid-flight.
            if self.active_when && self.phase == MotionPhase::Exited && !self.animating {
                self.current = config.initial;
                self.velocity = MotionVelocity::ZERO;
            }
            self.from = self.current;
            self.to = next_target;
            self.accumulated_secs = 0.0;
            self.delay = 0.0;
            self.completed_repeats = 0;
            self.last_scrub = None;
            self.animating = !self.current.approx_eq(next_target) || !self.velocity.is_settled(0.1);
            if !self.animating {
                self.current = next_target;
                self.velocity = MotionVelocity::ZERO;
            }
            self.phase = if !self.active_when {
                if self.animating {
                    MotionPhase::Exiting
                } else {
                    MotionPhase::Exited
                }
            } else if is_interactive {
                MotionPhase::Interactive
            } else if self.animating {
                MotionPhase::Entering
            } else {
                MotionPhase::Active
            };
            true
        } else {
            false
        }
    }

    #[inline]
    fn settled_phase(&self) -> MotionPhase {
        if !self.active_when {
            MotionPhase::Exited
        } else if self.interactive_override {
            MotionPhase::Interactive
        } else {
            MotionPhase::Active
        }
    }

    fn settled_target_pose(&self, config: MotionConfig) -> MotionPose {
        if !self.active_when {
            return config.inactive_pose();
        }
        if self.interactive_override {
            return self.to;
        }
        let eff_repeat = self.effective_repeat(config);
        if let Some(track) = config.keyframes
            && eff_repeat >= 0
        {
            let final_t = if config.reverse && (eff_repeat % 2 == 1) {
                0.0
            } else {
                1.0
            };
            return sample_track(track, final_t);
        }
        if eff_repeat > 0 && config.reverse && (eff_repeat % 2 == 1) {
            config.initial
        } else {
            config.animate
        }
    }

    fn snap_to_settled(&mut self, config: MotionConfig) {
        let settled_pose = self.settled_target_pose(config);
        self.from = settled_pose;
        self.to = settled_pose;
        self.current = settled_pose;
        self.velocity = MotionVelocity::ZERO;
        self.accumulated_secs = 0.0;
        self.delay = 0.0;
        self.completed_repeats = 0;
        self.animating = false;
        self.use_keyframes = false;
        self.phase = self.settled_phase();
        self.layout_tracker.snap_to_identity();
    }

    fn sample_tween_pose(&self, config: MotionConfig, curve: &[f32; 65], dir_t: f32) -> MotionPose {
        if self.use_keyframes
            && !self.interactive_override
            && let Some(track) = config.keyframes
        {
            return sample_track(track, dir_t);
        }
        let eased = sample_curve(curve, dir_t);
        self.from.lerp(self.to, eased)
    }

    /// Deterministically evaluates the pose at `elapsed` seconds (used by Tween playback & DevTools scrub).
    pub fn evaluate_elapsed(&self, config: MotionConfig, elapsed: f32) -> (MotionPose, bool) {
        if !elapsed.is_finite() {
            return if elapsed.is_infinite() && elapsed.is_sign_positive() {
                (self.to, false)
            } else {
                (self.from, true)
            };
        }
        let elapsed = elapsed.max(0.0);
        let delay = sanitize_delay(self.delay);
        if elapsed < delay {
            return (self.from, true);
        }
        let active_secs = elapsed - delay;

        match config.driver {
            TransitionDriver::Spring(spring) => {
                if self.use_keyframes && !self.interactive_override && config.keyframes.is_some() {
                    return self.evaluate_periodic(config, &LINEAR_CURVE, 0.5, active_secs);
                }
                let (pose, settled) = spring.evaluate_pose_at(self.from, self.to, active_secs);
                (pose, !settled)
            }
            TransitionDriver::Tween { duration, curve } => {
                self.evaluate_periodic(config, curve, duration, active_secs)
            }
        }
    }

    fn effective_repeat(&self, config: MotionConfig) -> i32 {
        if self.interactive_override
            || !self.active_when
            || (self.suppress_finite_repeat && config.repeat > 0)
        {
            0
        } else {
            config.repeat
        }
    }

    /// Wraps infinite tween clocks so `accumulated_secs` cannot grow until `dt` is absorbed.
    fn wrap_infinite_clock(&mut self, config: MotionConfig) {
        let duration = match config.driver {
            TransitionDriver::Tween { duration, .. } => duration,
            TransitionDriver::Spring(_) if self.use_keyframes && !self.interactive_override => 0.5,
            TransitionDriver::Spring(_) => return,
        };
        if self.effective_repeat(config) >= 0 {
            return;
        }
        if !self.accumulated_secs.is_finite() {
            self.accumulated_secs = 0.0;
            return;
        }
        let duration = if duration.is_finite() {
            duration.max(0.001)
        } else {
            0.001
        };
        let delay = sanitize_delay(self.delay);
        if self.accumulated_secs <= delay {
            return;
        }
        let cycle = if config.reverse {
            duration * 2.0
        } else {
            duration
        };
        let active = f64::from(self.accumulated_secs - delay);
        let wrapped = active.rem_euclid(f64::from(cycle)) as f32;
        self.accumulated_secs = delay + if wrapped.is_finite() { wrapped } else { 0.0 };
    }

    fn evaluate_periodic(
        &self,
        config: MotionConfig,
        curve: &[f32; 65],
        duration: f32,
        active_secs: f32,
    ) -> (MotionPose, bool) {
        let duration = if duration.is_finite() {
            duration.max(0.001)
        } else {
            0.001
        };
        if !active_secs.is_finite() {
            return if active_secs.is_infinite()
                && active_secs.is_sign_positive()
                && self.effective_repeat(config) >= 0
            {
                let final_t = if config.reverse && (self.effective_repeat(config) % 2 == 1) {
                    0.0
                } else {
                    1.0
                };
                (self.sample_tween_pose(config, curve, final_t), false)
            } else {
                (self.from, self.effective_repeat(config) < 0)
            };
        }
        let active_t = f64::from(active_secs) / f64::from(duration);
        let effective_repeat = self.effective_repeat(config);

        if effective_repeat < 0 {
            let cycle_len = if config.reverse { 2.0 } else { 1.0 };
            let wrapped = active_t.rem_euclid(cycle_len);
            let cycle = wrapped.floor() as u64;
            let frac = (wrapped - wrapped.floor()) as f32;
            let dir_t = directional_t(config.reverse, cycle, frac);
            return (self.sample_tween_pose(config, curve, dir_t), true);
        }

        let total_cycles = f64::from(effective_repeat) + 1.0;
        if active_t >= total_cycles {
            let final_t = if config.reverse && (effective_repeat % 2 == 1) {
                0.0
            } else {
                1.0
            };
            return (self.sample_tween_pose(config, curve, final_t), false);
        }

        let cycle = active_t.floor() as u64;
        let frac = (active_t - active_t.floor()) as f32;
        let dir_t = directional_t(config.reverse, cycle, frac);
        (self.sample_tween_pose(config, curve, dir_t), true)
    }

    /// Advances the animation by raw wall-clock delta `raw_dt_secs`.
    /// Returns `true` if another animation frame should be scheduled.
    pub fn tick(&mut self, config: MotionConfig, raw_dt_secs: f32) -> bool {
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        if replay_epoch != self.last_replay_epoch {
            return self.handle_replay(config, replay_epoch);
        }

        if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
            if self.last_scrub.map(f32::to_bits) != Some(scrub.to_bits()) {
                let (pose, _) = self.evaluate_elapsed(config, scrub);
                self.current = pose;
                self.last_scrub = Some(scrub);
            }
            return false;
        }

        if self.last_scrub.is_some() {
            self.last_scrub = None;
            if !self.animating {
                let (pose, _) = self.evaluate_elapsed(config, self.accumulated_secs);
                self.current = pose;
            }
        }

        if draki_runtime::anim_debug::is_anim_paused() {
            return false;
        }

        if self.reduced_motion() {
            if self.animating || self.layout_tracker.is_animating() {
                self.snap_to_settled(config);
            }
            return false;
        }

        // Settled/idle fast path: 0 heap allocations, 0 float math, 0 cache-line writes.
        if !self.animating && !self.layout_tracker.is_animating() {
            return false;
        }

        let scaled_dt = scaled_frame_dt(raw_dt_secs);

        let layout_running = self.layout_tracker.tick(config.layout_spring(), scaled_dt);

        if !self.animating {
            return layout_running;
        }

        let delay = sanitize_delay(self.delay);
        let prev_accumulated = if self.accumulated_secs.is_finite() {
            self.accumulated_secs
        } else {
            0.0
        };
        self.accumulated_secs = if scaled_dt.is_finite() {
            prev_accumulated + scaled_dt
        } else {
            prev_accumulated
        };
        self.wrap_infinite_clock(config);

        if self.accumulated_secs < delay {
            return true;
        }

        let still_running = match config.driver {
            TransitionDriver::Spring(spring)
                if !self.use_keyframes || self.interactive_override =>
            {
                let active_dt = if prev_accumulated < delay {
                    (self.accumulated_secs - delay).clamp(0.0, scaled_dt)
                } else {
                    scaled_dt
                };
                let (next_pose, next_vel, settled) =
                    spring.step_pose(self.current, self.to, self.velocity, active_dt);
                self.current = next_pose;
                self.velocity = next_vel;
                let eff_repeat = self.effective_repeat(config);
                if settled
                    && eff_repeat != 0
                    && (eff_repeat < 0 || self.completed_repeats < eff_repeat)
                {
                    if eff_repeat > 0 {
                        self.completed_repeats = self.completed_repeats.saturating_add(1);
                    }
                    if config.reverse {
                        std::mem::swap(&mut self.from, &mut self.to);
                    } else {
                        self.current = self.from;
                    }
                    self.velocity = MotionVelocity::ZERO;
                    self.accumulated_secs = delay;
                    true
                } else {
                    !settled
                }
            }
            _ => {
                let (pose, running) = self.evaluate_elapsed(config, self.accumulated_secs);
                self.current = pose;
                running
            }
        };

        if !still_running {
            self.animating = false;
            self.velocity = MotionVelocity::ZERO;
            self.phase = self.settled_phase();
        }

        still_running || layout_running
    }

    fn handle_replay(&mut self, config: MotionConfig, replay_epoch: u64) -> bool {
        self.last_replay_epoch = replay_epoch;
        if self.reduced_motion() {
            self.interactive_override = false;
            self.suppress_finite_repeat = false;
            self.snap_to_settled(config);
            if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
                let (pose, _) = self.evaluate_elapsed(config, scrub);
                self.current = pose;
                self.last_scrub = Some(scrub);
            } else {
                self.last_scrub = None;
            }
            return false;
        }

        let target = if self.active_when {
            config.animate
        } else {
            config.inactive_pose()
        };
        self.from = config.initial;
        self.to = target;
        self.current = config.initial;
        self.velocity = MotionVelocity::ZERO;
        self.accumulated_secs = 0.0;
        self.delay = sanitize_delay(config.delay);
        self.completed_repeats = 0;
        self.interactive_override = false;
        self.suppress_finite_repeat = false;
        self.use_keyframes = config.keyframes.is_some() && self.active_when;
        self.animating =
            !config.initial.approx_eq(target) || config.repeat != 0 || self.use_keyframes;
        if !self.animating {
            self.current = target;
        }
        self.phase = if !self.active_when {
            if self.animating {
                MotionPhase::Exiting
            } else {
                MotionPhase::Exited
            }
        } else if self.animating {
            MotionPhase::Entering
        } else {
            MotionPhase::Active
        };

        if let Some(scrub) = draki_runtime::anim_debug::anim_scrub_secs() {
            let (pose, _) = self.evaluate_elapsed(config, scrub);
            self.current = pose;
            self.last_scrub = Some(scrub);
            return false;
        }
        self.last_scrub = None;
        if draki_runtime::anim_debug::is_anim_paused() {
            return false;
        }
        self.is_animating()
    }
}

#[inline]
fn sanitize_delay(delay: f32) -> f32 {
    if delay.is_finite() {
        delay.max(0.0)
    } else {
        0.0
    }
}

fn directional_t(reverse: bool, cycle: u64, frac: f32) -> f32 {
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if reverse && cycle % 2 == 1 {
        1.0 - frac
    } else {
        frac
    }
}

fn scaled_frame_dt(raw_dt_secs: f32) -> f32 {
    let raw = if raw_dt_secs.is_finite() {
        raw_dt_secs.clamp(0.0, MAX_FRAME_DT)
    } else if raw_dt_secs.is_infinite() && raw_dt_secs.is_sign_positive() {
        MAX_FRAME_DT
    } else {
        0.0
    };
    let scale = draki_runtime::anim_debug::anim_time_scale();
    if !scale.is_finite() {
        return 0.0;
    }
    let scaled = raw * scale.max(0.0);
    if scaled.is_finite() {
        scaled
    } else {
        MAX_FRAME_DT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    struct AnimDebugGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl AnimDebugGuard {
        fn lock() -> Self {
            let guard = draki_runtime::sync::lock_or_recover(&crate::UNIT_TEST_LOCK);
            draki_runtime::anim_debug::reset_anim_debug();
            set_reduced_motion(false);
            Self { _guard: guard }
        }
    }

    impl Drop for AnimDebugGuard {
        fn drop(&mut self) {
            set_reduced_motion(false);
            draki_runtime::anim_debug::reset_anim_debug();
        }
    }

    #[test]
    fn sidebar_spring_retargets_smoothly_and_preserves_velocity() {
        let _g = AnimDebugGuard::lock();

        let cfg = MotionConfig {
            initial: MotionPose {
                width: Some(48.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(224.0),
                ..MotionPose::IDENTITY
            },
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            ..MotionConfig::default()
        };

        // Starts closed -> no initial flash, width = 48.
        let mut ctrl = MotionController::new(cfg, false);
        assert_eq!(ctrl.current_pose().width, Some(48.0));
        assert!(!ctrl.is_animating());

        // Toggle open -> begins animating toward 224.
        assert!(ctrl.set_active_when(cfg, true));
        assert!(ctrl.is_animating());
        for _ in 0..8 {
            ctrl.tick(cfg, 1.0 / 60.0);
        }
        let mid_w = ctrl.current_pose().width.unwrap();
        let mid_v = ctrl.velocity().width;
        assert!(mid_w > 65.0 && mid_w < 210.0);
        assert!(mid_v > 50.0);

        // Interrupt mid-flight back to closed: velocity is preserved (not zeroed).
        assert!(ctrl.set_active_when(cfg, false));
        assert!((ctrl.velocity().width - mid_v).abs() < 1e-4);
        assert_eq!(ctrl.phase(), MotionPhase::Exiting);

        // Settles cleanly back to 48.
        for _ in 0..240 {
            if !ctrl.tick(cfg, 1.0 / 60.0) {
                break;
            }
        }
        assert!(!ctrl.is_animating());
        assert_eq!(ctrl.current_pose().width, Some(48.0));
        assert_eq!(ctrl.phase(), MotionPhase::Exited);
    }

    #[test]
    fn unmount_on_exit_blocks_interaction_during_exit_and_unmounts_on_finish() {
        let _g = AnimDebugGuard::lock();

        let cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                width: Some(0.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                opacity: 1.0,
                width: Some(256.0),
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                opacity: 0.0,
                width: Some(0.0),
                ..MotionPose::IDENTITY
            }),
            while_hover: Some(MotionPose {
                opacity: 1.0,
                width: Some(260.0),
                ..MotionPose::IDENTITY
            }),
            while_tap: Some(MotionPose {
                opacity: 1.0,
                width: Some(250.0),
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Tween {
                duration: 0.2,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: true,
            ..MotionConfig::default()
        };

        let mut ctrl = MotionController::new(cfg, true);
        assert!(ctrl.is_mounted(cfg));
        assert!(ctrl.is_interactive(cfg));
        ctrl.tick(cfg, 0.25);
        assert_eq!(ctrl.phase(), MotionPhase::Active);

        // Begin exit -> still mounted for exit animation, but pointer inputs are rejected immediately.
        assert!(ctrl.set_active_when(cfg, false));
        assert!(ctrl.is_mounted(cfg));
        assert!(!ctrl.is_interactive(cfg));
        assert!(!ctrl.set_hovered(cfg, true));
        assert!(!ctrl.set_pressed(cfg, true));
        assert_eq!(ctrl.phase(), MotionPhase::Exiting);

        ctrl.tick(cfg, 0.1);
        assert!(ctrl.is_mounted(cfg));
        assert!((ctrl.current_pose().opacity - 0.5).abs() < 0.02);

        ctrl.tick(cfg, 0.15);
        assert_eq!(ctrl.phase(), MotionPhase::Exited);
        assert!(!ctrl.is_mounted(cfg));
        assert!(!ctrl.is_interactive(cfg));
        assert!(!ctrl.set_hovered(cfg, true));
        assert!(!ctrl.set_pressed(cfg, true));

        // Reopening must enter toward `animate`, proving rejected hover/press did not poison pointer state.
        assert!(ctrl.set_active_when(cfg, true));
        assert_eq!(ctrl.phase(), MotionPhase::Entering);
        assert!(!ctrl.tick(cfg, 0.25));
        assert_eq!(ctrl.phase(), MotionPhase::Active);
        assert!(ctrl.current_pose().approx_eq(cfg.animate));

        // Isolate `unmount_on_exit` from `is_collapsed_or_hidden()`: a visible slide-out exit must
        // still block interaction during `Exiting`.
        let visible_exit_cfg = MotionConfig {
            initial: MotionPose::transform(-200.0, 0.0, 1.0),
            animate: MotionPose::IDENTITY,
            exit: Some(MotionPose::transform(-200.0, 0.0, 1.0)),
            driver: TransitionDriver::Tween {
                duration: 0.2,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: true,
            ..MotionConfig::default()
        };
        assert!(!visible_exit_cfg.inactive_pose().is_collapsed_or_hidden());
        let mut slide = MotionController::new(visible_exit_cfg, true);
        assert!(!slide.tick(visible_exit_cfg, 0.25));
        assert!(slide.set_active_when(visible_exit_cfg, false));
        assert_eq!(slide.phase(), MotionPhase::Exiting);
        assert!(slide.is_mounted(visible_exit_cfg));
        assert!(!slide.is_interactive(visible_exit_cfg));
    }

    #[test]
    fn spring_delay_and_finite_reverse_repeat_complete_after_exact_cycles() {
        let _g = AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose::transform(0.0, 0.0, 1.0),
            animate: MotionPose::transform(100.0, 0.0, 1.0),
            driver: TransitionDriver::Spring(SpringParams::SNAPPY),
            delay: 0.1,
            repeat: 1,
            reverse: true,
            ..MotionConfig::default()
        };

        let mut ctrl = MotionController::new(cfg, true);
        assert!(ctrl.tick(cfg, 0.05));
        assert!(ctrl.current_pose().approx_eq(cfg.initial));

        // Advances past delay, reaches animate, reverses back to initial, then settles cleanly.
        let mut settled = false;
        for _ in 0..400 {
            if !ctrl.tick(cfg, 1.0 / 60.0) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(ctrl.current_pose().approx_eq(cfg.initial));
        assert_eq!(ctrl.phase(), MotionPhase::Active);
    }

    #[test]
    fn controller_obeys_anim_debug_pause_scale_scrub_and_replay() {
        let _g = AnimDebugGuard::lock();

        let cfg = MotionConfig {
            initial: MotionPose::transform(0.0, 0.0, 1.0),
            animate: MotionPose::transform(100.0, 20.0, 2.0),
            driver: TransitionDriver::Tween {
                duration: 1.0,
                curve: &LINEAR_CURVE,
            },
            ..MotionConfig::default()
        };
        let mut ctrl = MotionController::new(cfg, true);

        draki_runtime::anim_debug::set_anim_time_scale(0.5);
        assert!(ctrl.tick(cfg, 0.5));
        assert!(
            ctrl.current_pose()
                .approx_eq(MotionPose::transform(25.0, 5.0, 1.25))
        );

        draki_runtime::anim_debug::set_anim_paused(true);
        assert!(!ctrl.is_animating());
        assert!(!ctrl.tick(cfg, 1.0));
        assert!(
            ctrl.current_pose()
                .approx_eq(MotionPose::transform(25.0, 5.0, 1.25))
        );

        draki_runtime::anim_debug::set_anim_paused(false);
        draki_runtime::anim_debug::set_anim_time_scale(1.0);
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.75));
        assert!(!ctrl.is_animating());
        assert!(!ctrl.tick(cfg, 0.1));
        assert!(
            ctrl.current_pose()
                .approx_eq(MotionPose::transform(75.0, 15.0, 1.75))
        );

        draki_runtime::anim_debug::set_anim_scrub_secs(None);
        assert!(ctrl.is_animating());
        draki_runtime::anim_debug::trigger_anim_replay();
        assert!(ctrl.tick(cfg, 0.0));
        assert!(ctrl.current_pose().approx_eq(cfg.initial));
    }

    #[test]
    fn persistent_visible_collapsed_motion_remains_interactive_while_hidden_inactive_blocks() {
        let _g = AnimDebugGuard::lock();

        // Persistent 48px icon rail <-> 224px dock (`unmount_on_exit = false`, visible inactive pose).
        let rail_cfg = MotionConfig {
            initial: MotionPose {
                width: Some(48.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(224.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                width: Some(48.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            unmount_on_exit: false,
            ..MotionConfig::default()
        };

        let mut rail = MotionController::new(rail_cfg, false);
        assert_eq!(rail.phase(), MotionPhase::Exited);
        assert!(rail.is_mounted(rail_cfg));
        assert!(rail.is_interactive(rail_cfg));

        assert!(rail.set_active_when(rail_cfg, true));
        assert!(rail.tick(rail_cfg, 1.0 / 60.0));
        assert!(rail.current_pose().width.unwrap() > 48.0);
        assert!(rail.is_interactive(rail_cfg));

        assert!(rail.set_active_when(rail_cfg, false));
        assert_eq!(rail.phase(), MotionPhase::Exiting);
        assert!(rail.is_interactive(rail_cfg));

        // Non-unmounting fade-out (`opacity: 0.0` when inactive) must block in both Exiting & Exited.
        let fade_cfg = MotionConfig {
            initial: MotionPose {
                opacity: 0.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose::IDENTITY,
            unmount_on_exit: false,
            ..MotionConfig::default()
        };
        let mut fade = MotionController::new(fade_cfg, false);
        assert_eq!(fade.phase(), MotionPhase::Exited);
        assert!(!fade.is_interactive(fade_cfg));

        assert!(fade.set_active_when(fade_cfg, true));
        assert!(fade.tick(fade_cfg, 0.1));
        assert!(fade.current_pose().opacity > 0.1);
        assert!(fade.is_interactive(fade_cfg));

        assert!(fade.set_active_when(fade_cfg, false));
        assert_eq!(fade.phase(), MotionPhase::Exiting);
        assert!(!fade.is_interactive(fade_cfg));

        assert!(!fade.tick(fade_cfg, 0.5));
        assert_eq!(fade.phase(), MotionPhase::Exited);
        assert!(fade.is_mounted(fade_cfg));
        assert!(!fade.is_interactive(fade_cfg));

        // Non-unmounting zero-width collapse (`width: 0.0`, `opacity: 1.0`) must also block in Exiting & Exited.
        let zero_width_cfg = MotionConfig {
            initial: MotionPose {
                width: Some(0.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(240.0),
                opacity: 1.0,
                ..MotionPose::IDENTITY
            },
            driver: TransitionDriver::Tween {
                duration: 0.2,
                curve: &LINEAR_CURVE,
            },
            unmount_on_exit: false,
            ..MotionConfig::default()
        };
        let mut drawer = MotionController::new(zero_width_cfg, false);
        assert!(!drawer.is_interactive(zero_width_cfg));
        assert!(drawer.set_active_when(zero_width_cfg, true));
        assert!(drawer.tick(zero_width_cfg, 0.1));
        assert!(drawer.is_interactive(zero_width_cfg));
        assert!(drawer.set_active_when(zero_width_cfg, false));
        assert_eq!(drawer.phase(), MotionPhase::Exiting);
        assert!(!drawer.is_interactive(zero_width_cfg));
        assert!(!drawer.tick(zero_width_cfg, 0.3));
        assert_eq!(drawer.phase(), MotionPhase::Exited);
        assert!(!drawer.is_interactive(zero_width_cfg));
    }

    #[test]
    fn spring_repeat_without_reverse_replays_original_endpoints() {
        let _g = AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose::transform(0.0, 0.0, 1.0),
            animate: MotionPose::transform(100.0, 0.0, 1.0),
            driver: TransitionDriver::Spring(SpringParams::new(900.0, 60.0, 1.0)),
            repeat: -1,
            reverse: false,
            ..MotionConfig::default()
        };
        let mut ctrl = MotionController::new(cfg, true);
        let mut restarts = 0;
        let mut saw_high = false;
        for _ in 0..1200 {
            ctrl.tick(cfg, 1.0 / 60.0);
            let x = ctrl.current_pose().x;
            assert!(x.is_finite(), "repeat pose poisoned");
            if x > 90.0 {
                saw_high = true;
            } else if saw_high && x < 15.0 {
                restarts += 1;
                saw_high = false;
            }
        }
        assert!(
            restarts >= 3,
            "non-reversing spring must keep replaying from the original pose, restarts={restarts}"
        );

        let finite = MotionConfig { repeat: 2, ..cfg };
        let mut ctrl = MotionController::new(finite, true);
        let mut restarts = 0;
        let mut saw_high = false;
        let mut running = true;
        let mut frames = 0;
        while running && frames < 2000 {
            running = ctrl.tick(finite, 1.0 / 60.0);
            frames += 1;
            let x = ctrl.current_pose().x;
            if x > 90.0 {
                saw_high = true;
            } else if saw_high && x < 15.0 {
                restarts += 1;
                saw_high = false;
            }
        }
        assert!(!running, "finite repeat must settle");
        assert_eq!(restarts, 2, "repeat=2 plays the outward trip three times");
        assert!(ctrl.current_pose().x > 95.0);
    }

    #[test]
    fn tween_dt_is_clamped_and_infinite_repeat_does_not_lose_precision() {
        let _g = AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose::transform(0.0, 0.0, 1.0),
            animate: MotionPose::transform(100.0, 0.0, 1.0),
            driver: TransitionDriver::Tween {
                duration: 2.0,
                curve: &LINEAR_CURVE,
            },
            ..MotionConfig::default()
        };
        let mut ctrl = MotionController::new(cfg, true);
        assert!(ctrl.tick(cfg, f32::NAN));
        assert!(ctrl.current_pose().approx_eq(cfg.initial));
        assert!(ctrl.tick(cfg, f32::INFINITY));
        assert!(
            (ctrl.current_pose().x - 50.0).abs() < 1e-3,
            "a hitch must clamp to 1s, got {}",
            ctrl.current_pose().x
        );

        let loop_cfg = MotionConfig {
            driver: TransitionDriver::Tween {
                duration: 0.4,
                curve: &LINEAR_CURVE,
            },
            repeat: -1,
            ..cfg
        };
        let mut ctrl = MotionController::new(loop_cfg, true);
        for _ in 0..4000 {
            assert!(ctrl.tick(loop_cfg, 0.1));
            assert!(ctrl.current_pose().x.is_finite());
        }
        assert!(ctrl.is_animating());
        let before = ctrl.current_pose().x;
        assert!(ctrl.tick(loop_cfg, 0.05));
        assert!(
            (ctrl.current_pose().x - before).abs() > 1.0,
            "infinite tween clock froze at {before}"
        );
        let big = 10_000_000.0_f32;
        let duration = 0.4_f32;
        let wrapped_t = (f64::from(big) / f64::from(duration)).rem_euclid(1.0);
        let small = (wrapped_t * f64::from(duration)) as f32;
        let (huge, huge_running) = ctrl.evaluate_elapsed(loop_cfg, big);
        let (precise, precise_running) = ctrl.evaluate_elapsed(loop_cfg, small);
        assert!(huge_running && precise_running);
        assert!(
            huge.approx_eq(precise),
            "huge scrub {} diverged from wrapped {}",
            huge.x,
            precise.x
        );
    }

    #[test]
    fn skip_initial_enter_starts_at_animate_when_active_but_still_animates_on_toggle() {
        let _g = AnimDebugGuard::lock();
        let cfg = MotionConfig {
            initial: MotionPose {
                width: Some(64.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                width: Some(236.0),
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                width: Some(64.0),
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(SpringParams::SIDEBAR),
            clip: true,
            skip_initial_enter: true,
            ..MotionConfig::default()
        };

        // Mounted open (`active_when == true`) starts settled at 236px without boot relayout jitter.
        let mut open_ctrl = MotionController::new(cfg, true);
        assert_eq!(open_ctrl.current_pose().width, Some(236.0));
        assert_eq!(open_ctrl.phase(), MotionPhase::Active);
        assert!(!open_ctrl.is_animating());

        // Interactive collapse still animates smoothly via spring down to 64px.
        assert!(open_ctrl.set_active_when(cfg, false));
        assert_eq!(open_ctrl.phase(), MotionPhase::Exiting);
        assert!(open_ctrl.is_animating());
        for _ in 0..240 {
            if !open_ctrl.tick(cfg, 1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(open_ctrl.current_pose().width, Some(64.0));
        assert_eq!(open_ctrl.phase(), MotionPhase::Exited);

        // Interactive expand animates smoothly via spring back to 236px.
        assert!(open_ctrl.set_active_when(cfg, true));
        assert_eq!(open_ctrl.phase(), MotionPhase::Entering);
        assert!(open_ctrl.is_animating());
        for _ in 0..240 {
            if !open_ctrl.tick(cfg, 1.0 / 60.0) {
                break;
            }
        }
        assert_eq!(open_ctrl.current_pose().width, Some(236.0));
        assert_eq!(open_ctrl.phase(), MotionPhase::Active);

        // Mounted closed (`active_when == false`) still starts settled at 64px.
        let closed_ctrl = MotionController::new(cfg, false);
        assert_eq!(closed_ctrl.current_pose().width, Some(64.0));
        assert_eq!(closed_ctrl.phase(), MotionPhase::Exited);
        assert!(!closed_ctrl.is_animating());
    }
}
