//! Executable Gherkin BDD runner for `draki-motion` (`@motion-rs` scenarios in
//! `tests/bdd/specs/core_motion_and_chart.feature`).

use std::sync::{Mutex, MutexGuard};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_motion::{
    ChannelTolerance, DecayParams, LINEAR_CURVE, LayoutRect, LayoutTracker, MotionConfig,
    MotionController, MotionPhase, MotionPose, SharedLayoutRegistry, SpringParams,
    TransitionDriver, evaluate_cubic_bezier, sample_curve, sample_track, spring_from_bounce,
};

static MOTION_GLOBAL_LOCK: Mutex<()> = Mutex::new(());

struct MotionGlobalGuard {
    _lock: MutexGuard<'static, ()>,
}

impl MotionGlobalGuard {
    fn lock() -> Self {
        let lock = MOTION_GLOBAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        Self::reset_globals();
        Self { _lock: lock }
    }

    fn reset_globals() {
        SharedLayoutRegistry::clear();
        draki_runtime::anim_debug::reset_anim_debug();
        draki_motion::set_reduced_motion(false);
    }
}

impl Drop for MotionGlobalGuard {
    fn drop(&mut self) {
        Self::reset_globals();
    }
}

struct CurveSampleOutputs {
    curve_low: f32,
    curve_high: f32,
    curve_mid: f32,
    curve_expected_mid: f32,
    track_low: MotionPose,
    track_high: MotionPose,
    track_mid: MotionPose,
    track_expected_low: MotionPose,
    track_expected_high: MotionPose,
    track_expected_mid: MotionPose,
    bezier_low: f32,
    bezier_high: f32,
    bezier_linear: f32,
    bezier_parametric: Vec<(f32, f32)>,
}

struct InteractiveDebugOutputs {
    hover_triggered: bool,
    hover_pose: MotionPose,
    expected_hover: MotionPose,
    tap_triggered: bool,
    tap_pose: MotionPose,
    expected_tap: MotionPose,
    release_to_hover: bool,
    release_hover_pose: MotionPose,
    hover_while_pressed_changed: bool,
    pose_after_hover_while_pressed: MotionPose,
    clear_triggered: bool,
    cleared_pose: MotionPose,
    delay_mid_active: bool,
    delay_mid_pose: MotionPose,
    delay_peak_x: f32,
    delay_high_excursions: usize,
    delay_settled: bool,
    delay_final_pose: MotionPose,
    delay_expected_initial: MotionPose,
    mounted_active: bool,
    interactive_active: bool,
    exit_triggered: bool,
    mounted_exiting: bool,
    interactive_exiting: bool,
    hover_during_exit_rejected: bool,
    mounted_exited: bool,
    exited_phase: MotionPhase,
    scaled_active: bool,
    scaled_x: f32,
    paused_active: bool,
    paused_x: f32,
    scrubbed_x: f32,
    replay_active: bool,
    replay_x: f32,
}

#[derive(Default)]
struct MotionWorld {
    global_guard: Option<MotionGlobalGuard>,
    underdamped: Option<SpringParams>,
    critical: Option<SpringParams>,
    overdamped: Option<SpringParams>,
    under_max: f32,
    under_settled: bool,
    under_final: f32,
    crit_overshot: bool,
    crit_settled: bool,
    crit_final: f32,
    over_monotonic: bool,
    over_settled: bool,
    over_final: f32,
    over_zero_dt: (f32, f32, bool),
    over_big_dt: (f32, f32),
    over_cap_dt: (f32, f32),
    decay: Option<DecayParams>,
    decay_step_vel: f32,
    decay_step_pos: f32,
    decay_step_done: bool,
    decay_expected_vel: f32,
    decay_expected_pos: f32,
    decay_hitch: (f32, f32),
    decay_capped: (f32, f32),
    decay_settled: bool,
    decay_final_vel: f32,
    decay_final_pos: f32,
    decay_projected: f32,
    quad_curve: Option<[f32; 65]>,
    pose_track: Option<[MotionPose; 65]>,
    curve_outputs: Option<CurveSampleOutputs>,
    layout_id: Option<&'static str>,
    initial_dx: f32,
    initial_scale_x: f32,
    flip_settled: bool,
    flip_identity: bool,
    sidebar_cfg: Option<MotionConfig>,
    initial_mount_width: Option<f32>,
    initial_mount_animating: bool,
    retarget_width_at_turn: f32,
    retarget_width_first_step: f32,
    retarget_vel_before: f32,
    retarget_vel_after: f32,
    retarget_final_width: Option<f32>,
    retarget_final_phase: Option<MotionPhase>,
    interactive_debug: Option<InteractiveDebugOutputs>,
}

impl MotionWorld {
    fn acquire_clean_globals(&mut self) {
        if self.global_guard.is_none() {
            self.global_guard = Some(MotionGlobalGuard::lock());
        } else {
            MotionGlobalGuard::reset_globals();
        }
    }

    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "underdamped, critically damped, and overdamped SpringParams including spring_from_bounce conversions" =>
            {
                self.underdamped = Some(SpringParams::new(260.0, 12.0, 1.0));
                self.critical = Some(spring_from_bounce(0.0, 0.35));
                self.overdamped = Some(spring_from_bounce(-0.5, 0.4));
            }
            "each spring steps from start to target at fixed frame intervals and with huge dt" => {
                let tol = ChannelTolerance::new(0.05, 0.2);

                // Underdamped
                let under = self.underdamped.expect("underdamped");
                let (mut pos, mut vel) = (0.0, 0.0);
                self.under_max = 0.0;
                self.under_settled = false;
                for _ in 0..300 {
                    let (np, nv, done) = under.step_scalar(pos, 100.0, vel, 1.0 / 60.0, tol);
                    pos = np;
                    vel = nv;
                    self.under_max = self.under_max.max(pos);
                    if done {
                        self.under_settled = true;
                        break;
                    }
                }
                self.under_final = pos;

                // Critically damped
                let crit = self.critical.expect("critical");
                let (mut cpos, mut cvel) = (48.0, 0.0);
                self.crit_overshot = false;
                self.crit_settled = false;
                for _ in 0..240 {
                    let (np, nv, done) = crit.step_scalar(cpos, 224.0, cvel, 1.0 / 120.0, tol);
                    if np > 224.05 {
                        self.crit_overshot = true;
                    }
                    cpos = np;
                    cvel = nv;
                    if done {
                        self.crit_settled = true;
                        break;
                    }
                }
                self.crit_final = cpos;

                // Overdamped + huge dt clamp
                let over = self.overdamped.expect("overdamped");
                self.over_zero_dt = over.step_scalar(0.0, 200.0, 0.0, 0.0, tol);
                let (p_big, v_big, _) = over.step_scalar(0.0, 200.0, 0.0, 10.0, tol);
                let (p_cap, v_cap, _) = over.step_scalar(0.0, 200.0, 0.0, 0.25, tol);
                self.over_big_dt = (p_big, v_big);
                self.over_cap_dt = (p_cap, v_cap);

                let (mut opos, mut ovel) = (0.0, 0.0);
                self.over_monotonic = true;
                self.over_settled = false;
                for _ in 0..400 {
                    let (np, nv, done) = over.step_scalar(opos, 200.0, ovel, 1.0 / 60.0, tol);
                    if np < opos - 1e-4 || np > 200.0 + 1e-4 {
                        self.over_monotonic = false;
                    }
                    opos = np;
                    ovel = nv;
                    if done {
                        self.over_settled = true;
                        break;
                    }
                }
                self.over_final = opos;
            }
            "the underdamped spring overshoots past the target before settling" => {
                assert!(self.under_max > 105.0, "max={}", self.under_max);
                assert!(self.under_settled);
                assert_eq!(self.under_final, 100.0);
            }
            "the critically damped spring settles at target without overshoot" => {
                assert!(!self.crit_overshot);
                assert!(self.crit_settled);
                assert_eq!(self.crit_final, 224.0);
            }
            "the overdamped spring advances monotonically without overshoot and clamps huge dt safely" =>
            {
                assert_eq!(self.over_zero_dt, (0.0, 0.0, false));
                assert!(self.over_monotonic);
                assert!(self.over_settled);
                assert_eq!(self.over_final, 200.0);
                assert!((self.over_big_dt.0 - self.over_cap_dt.0).abs() < 1e-5);
                assert!((self.over_big_dt.1 - self.over_cap_dt.1).abs() < 1e-5);
                assert!(self.over_big_dt.0 <= 200.0);
            }
            "default DecayParams with initial position 10.0 and velocity 400.0" => {
                self.decay = Some(DecayParams::default());
            }
            "exponential decay steps across frames and clamps a 10.0s frame hitch" => {
                let decay = self.decay.expect("decay");
                let dt = 0.1_f32;
                let exp_factor = (-dt / decay.time_constant).exp();
                let (dp, dv, done) = decay.step_scalar(10.0, 400.0, dt);
                self.decay_step_pos = dp;
                self.decay_step_vel = dv;
                self.decay_step_done = done;
                self.decay_expected_vel = 400.0 * exp_factor;
                self.decay_expected_pos = 10.0 + 400.0 * decay.time_constant * (1.0 - exp_factor);

                let (hp, hv, _) = decay.step_scalar(10.0, 400.0, 10.0);
                let (mp, mv, _) = decay.step_scalar(10.0, 400.0, 0.25);
                self.decay_hitch = (hp, hv);
                self.decay_capped = (mp, mv);

                self.decay_projected = decay.projected_target(10.0, 400.0);
                let (mut pos, mut vel, mut settled) = (10.0, 400.0, false);
                for _ in 0..300 {
                    let (np, nv, d) = decay.step_scalar(pos, vel, 1.0 / 60.0);
                    pos = np;
                    vel = nv;
                    if d {
                        settled = true;
                        break;
                    }
                }
                self.decay_settled = settled;
                self.decay_final_vel = vel;
                self.decay_final_pos = pos;
            }
            "single-step velocity matches v0 * exp(-dt / tau) and final settled position aligns with projected_target" =>
            {
                let decay = self.decay.expect("decay");
                assert!(!self.decay_step_done);
                assert!((self.decay_step_vel - self.decay_expected_vel).abs() < 1e-3);
                assert!((self.decay_step_pos - self.decay_expected_pos).abs() < 1e-3);
                assert!((self.decay_hitch.0 - self.decay_capped.0).abs() < 1e-5);
                assert!((self.decay_hitch.1 - self.decay_capped.1).abs() < 1e-5);
                assert!(self.decay_settled && self.decay_final_vel == 0.0);
                assert!(
                    (self.decay_final_pos - self.decay_projected).abs()
                        <= decay.rest_speed * decay.time_constant + 0.5
                );
            }
            "a quadratic 65-point curve LUT, a 65-point MotionPose track, and standard cubic-bezier tuples" =>
            {
                let mut curve = [0.0_f32; 65];
                for (i, slot) in curve.iter_mut().enumerate() {
                    let t = i as f32 / 64.0;
                    *slot = t * t;
                }
                self.quad_curve = Some(curve);
                let a = MotionPose::transform(0.0, 10.0, 1.0);
                let b = MotionPose::transform(64.0, -54.0, 2.0);
                self.pose_track = Some(std::array::from_fn(|i| {
                    let t = i as f32 / 64.0;
                    a.lerp(b, t * t)
                }));
                self.curve_outputs = None;
            }
            "sample_curve, sample_track, and evaluate_cubic_bezier are sampled at interior and out-of-range inputs" =>
            {
                let quad_curve = self.quad_curve.as_ref().expect("quad curve");
                let track = self.pose_track.as_ref().expect("pose track");
                let cubic = |p1: f32, p2: f32, u: f32| {
                    let inv = 1.0 - u;
                    3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
                };
                let mut bezier_parametric = Vec::new();
                for (x1, y1, x2, y2) in [(0.22, 1.0, 0.36, 1.0), (0.34, 1.56, 0.64, 1.0)] {
                    for u in [0.15_f32, 0.5, 0.85] {
                        let x = cubic(x1, x2, u);
                        let expected_y = cubic(y1, y2, u);
                        let actual_y = evaluate_cubic_bezier(x1, y1, x2, y2, x);
                        bezier_parametric.push((actual_y, expected_y));
                    }
                }

                self.curve_outputs = Some(CurveSampleOutputs {
                    curve_low: sample_curve(quad_curve, -0.5),
                    curve_high: sample_curve(quad_curve, 1.5),
                    curve_mid: sample_curve(quad_curve, 16.5 / 64.0),
                    curve_expected_mid: 0.5 * (quad_curve[16] + quad_curve[17]),
                    track_low: sample_track(track, -0.25),
                    track_high: sample_track(track, 1.25),
                    track_mid: sample_track(track, 16.5 / 64.0),
                    track_expected_low: track[0],
                    track_expected_high: track[64],
                    track_expected_mid: track[16].lerp(track[17], 0.5),
                    bezier_low: evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, -0.2),
                    bezier_high: evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, 1.2),
                    bezier_linear: evaluate_cubic_bezier(0.25, 0.25, 0.75, 0.75, 0.37),
                    bezier_parametric,
                });
            }
            "out-of-range inputs clamp to endpoints and cubic-bezier outputs match exact parametric B_y(u) identities" =>
            {
                let out = self.curve_outputs.as_ref().expect("curves sampled");
                assert!((out.curve_low - 0.0).abs() < 1e-6);
                assert!((out.curve_high - 1.0).abs() < 1e-6);
                assert!((out.curve_mid - out.curve_expected_mid).abs() < 1e-6);

                assert!(out.track_low.approx_eq(out.track_expected_low));
                assert!(out.track_high.approx_eq(out.track_expected_high));
                assert!(out.track_mid.approx_eq(out.track_expected_mid));

                assert_eq!(out.bezier_low, 0.0);
                assert_eq!(out.bezier_high, 1.0);
                assert!((out.bezier_linear - 0.37).abs() < 1e-6);
                assert_eq!(out.bezier_parametric.len(), 6);
                for &(actual_y, expected_y) in &out.bezier_parametric {
                    assert!((actual_y - expected_y).abs() < 1e-4);
                }
            }
            "a cleared SharedLayoutRegistry with recorded tab pill bounds (10, 20, 80, 32)" => {
                self.acquire_clean_globals();
                let id = "bdd-shared-tab-pill";
                self.layout_id = Some(id);
                SharedLayoutRegistry::record(id, LayoutRect::new(10.0, 20.0, 80.0, 32.0));
            }
            "a new LayoutTracker observes moved bounds (130, 20, 120, 32) for the same layoutId and ticks to rest" =>
            {
                let id = self.layout_id.expect("layout_id");
                let mut tracker = LayoutTracker::new();
                assert!(tracker.observe(LayoutRect::new(130.0, 20.0, 120.0, 32.0), Some(id)));
                self.initial_dx = tracker.delta().dx;
                self.initial_scale_x = tracker.delta().scale_x;

                self.flip_settled = false;
                for _ in 0..240 {
                    if !tracker.tick(SpringParams::SIDEBAR, 1.0 / 60.0) {
                        self.flip_settled = true;
                        break;
                    }
                }
                self.flip_identity = tracker.delta().is_identity();
            }
            "the tracker starts with inverse dx -140.0 and scale_x 0.6667 and springs smoothly to identity" =>
            {
                assert!((self.initial_dx - (-140.0)).abs() < 1e-3);
                assert!((self.initial_scale_x - (80.0 / 120.0)).abs() < 1e-3);
                assert!(self.flip_settled);
                assert!(self.flip_identity);
            }
            "a fresh tracker suppresses first-mount and sub-0.5px jitter while clamping extreme resizes within [0.2, 5.0]" =>
            {
                let mut tracker = LayoutTracker::new();
                assert!(!tracker.observe(LayoutRect::new(0.0, 0.0, 100.0, 40.0), None));
                assert!(!tracker.is_animating());
                assert!(!tracker.observe(LayoutRect::new(0.3, -0.2, 100.4, 39.8), None));
                assert!(!tracker.is_animating());
                assert!(tracker.observe(LayoutRect::new(50.0, 0.0, 5.0, 40.0), None));
                assert_eq!(tracker.delta().scale_x, 5.0);
                assert!(tracker.observe(LayoutRect::new(100.0, 0.0, 0.0, 40.0), None));
                assert!(tracker.delta().scale_x.is_finite());
            }
            "a sidebar spring MotionConfig animating width from 48.0 to 224.0" => {
                self.acquire_clean_globals();
                self.sidebar_cfg = Some(MotionConfig {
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
                });
            }
            "a MotionController mounts with active_when=false, opens mid-flight, and reverses before settling" =>
            {
                let cfg = self.sidebar_cfg.expect("sidebar_cfg");
                let mut ctrl = MotionController::new(cfg, false);
                self.initial_mount_width = ctrl.current_pose().width;
                self.initial_mount_animating = ctrl.is_animating();

                assert!(ctrl.set_active_when(cfg, true));
                for _ in 0..8 {
                    ctrl.tick(cfg, 1.0 / 60.0);
                }
                self.retarget_width_at_turn = ctrl.current_pose().width.expect("width");
                self.retarget_vel_before = ctrl.velocity().width;
                assert!(ctrl.set_active_when(cfg, false));
                self.retarget_vel_after = ctrl.velocity().width;
                assert!(ctrl.tick(cfg, 1.0 / 240.0));
                self.retarget_width_first_step = ctrl.current_pose().width.expect("width");

                for _ in 0..240 {
                    if !ctrl.tick(cfg, 1.0 / 60.0) {
                        break;
                    }
                }
                self.retarget_final_width = ctrl.current_pose().width;
                self.retarget_final_phase = Some(ctrl.phase());
            }
            "initial mount starts settled at width 48.0 with no animation flash" => {
                assert_eq!(self.initial_mount_width, Some(48.0));
                assert!(!self.initial_mount_animating);
            }
            "mid-flight retarget preserves positive outward velocity before turning smoothly back to 48.0" =>
            {
                assert!(self.retarget_vel_before > 50.0);
                assert!((self.retarget_vel_after - self.retarget_vel_before).abs() < 1e-4);
                assert!(
                    self.retarget_width_first_step > self.retarget_width_at_turn,
                    "outward momentum must carry width past {} on first step, got {}",
                    self.retarget_width_at_turn,
                    self.retarget_width_first_step
                );
                assert_eq!(self.retarget_final_width, Some(48.0));
                assert_eq!(self.retarget_final_phase, Some(MotionPhase::Exited));
            }
            "interactive, delayed-repeat, and unmount_on_exit MotionConfig definitions with reset anim_debug" =>
            {
                self.acquire_clean_globals();
                self.interactive_debug = None;
            }
            "hover/tap transitions, delayed finite reverse repeats, exit unmounting, and anim_debug pause/scale/scrub/replay are exercised" =>
            {
                // 1. while_tap priority over while_hover + clear_pointer
                let expected_hover = MotionPose::transform(0.0, -2.0, 1.05);
                let expected_tap = MotionPose::transform(0.0, 1.0, 0.96);
                let btn_cfg = MotionConfig {
                    initial: MotionPose::IDENTITY,
                    animate: MotionPose::IDENTITY,
                    while_hover: Some(expected_hover),
                    while_tap: Some(expected_tap),
                    driver: TransitionDriver::Tween {
                        duration: 0.1,
                        curve: &LINEAR_CURVE,
                    },
                    ..MotionConfig::default()
                };
                let mut btn = MotionController::new(btn_cfg, true);
                let hover_triggered = btn.set_hovered(btn_cfg, true);
                btn.tick(btn_cfg, 0.2);
                let hover_pose = btn.current_pose();
                let tap_triggered = btn.set_pressed(btn_cfg, true);
                btn.tick(btn_cfg, 0.2);
                let tap_pose = btn.current_pose();
                let release_to_hover = btn.set_pressed(btn_cfg, false);
                btn.tick(btn_cfg, 0.2);
                let release_hover_pose = btn.current_pose();
                let clear_triggered = btn.clear_pointer(btn_cfg);
                btn.tick(btn_cfg, 0.2);
                let cleared_pose = btn.current_pose();
                assert!(btn.set_pressed(btn_cfg, true));
                btn.tick(btn_cfg, 0.2);
                let hover_while_pressed_changed = btn.set_hovered(btn_cfg, true);
                btn.tick(btn_cfg, 0.2);
                let pose_after_hover_while_pressed = btn.current_pose();

                // 2. Delay + finite reverse repeat
                let rep_cfg = MotionConfig {
                    initial: MotionPose::transform(0.0, 0.0, 1.0),
                    animate: MotionPose::transform(100.0, 0.0, 1.0),
                    driver: TransitionDriver::Spring(SpringParams::SNAPPY),
                    delay: 0.1,
                    repeat: 1,
                    reverse: true,
                    ..MotionConfig::default()
                };
                let mut rep = MotionController::new(rep_cfg, true);
                let delay_mid_active = rep.tick(rep_cfg, 0.05) && rep.tick(rep_cfg, 0.04);
                let delay_mid_pose = rep.current_pose();
                let mut delay_peak_x = delay_mid_pose.x;
                let mut delay_high_excursions = 0usize;
                let mut in_high_zone = false;
                let mut delay_settled = false;
                for _ in 0..400 {
                    let running = rep.tick(rep_cfg, 1.0 / 60.0);
                    let x = rep.current_pose().x;
                    delay_peak_x = delay_peak_x.max(x);
                    if !in_high_zone && x > 95.0 {
                        delay_high_excursions += 1;
                        in_high_zone = true;
                    } else if in_high_zone && x < 10.0 {
                        in_high_zone = false;
                    }
                    if !running {
                        delay_settled = true;
                        break;
                    }
                }
                let delay_final_pose = rep.current_pose();

                // 3. unmount_on_exit + anim_debug pause/scale/scrub/replay
                let exit_cfg = MotionConfig {
                    initial: MotionPose {
                        opacity: 0.0,
                        ..MotionPose::IDENTITY
                    },
                    animate: MotionPose::IDENTITY,
                    exit: Some(MotionPose {
                        opacity: 0.0,
                        ..MotionPose::IDENTITY
                    }),
                    driver: TransitionDriver::Tween {
                        duration: 0.2,
                        curve: &LINEAR_CURVE,
                    },
                    unmount_on_exit: true,
                    ..MotionConfig::default()
                };
                let mut panel = MotionController::new(exit_cfg, true);
                panel.tick(exit_cfg, 0.25);
                let mounted_active = panel.is_mounted(exit_cfg);
                let interactive_active = panel.is_interactive(exit_cfg);
                let exit_triggered = panel.set_active_when(exit_cfg, false);
                let mounted_exiting = panel.is_mounted(exit_cfg);
                let interactive_exiting = panel.is_interactive(exit_cfg);
                let hover_during_exit_rejected = !panel.set_hovered(exit_cfg, true);
                panel.tick(exit_cfg, 0.25);
                let mounted_exited = panel.is_mounted(exit_cfg);
                let exited_phase = panel.phase();

                let dbg_cfg = MotionConfig {
                    initial: MotionPose::transform(0.0, 0.0, 1.0),
                    animate: MotionPose::transform(100.0, 0.0, 1.0),
                    driver: TransitionDriver::Tween {
                        duration: 1.0,
                        curve: &LINEAR_CURVE,
                    },
                    ..MotionConfig::default()
                };
                let mut dbg_ctrl = MotionController::new(dbg_cfg, true);
                draki_runtime::anim_debug::set_anim_time_scale(0.5);
                let scaled_active = dbg_ctrl.tick(dbg_cfg, 0.5);
                let scaled_x = dbg_ctrl.current_pose().x;
                draki_runtime::anim_debug::set_anim_paused(true);
                let paused_active = dbg_ctrl.tick(dbg_cfg, 1.0);
                let paused_x = dbg_ctrl.current_pose().x;
                draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.75));
                dbg_ctrl.tick(dbg_cfg, 0.0);
                let scrubbed_x = dbg_ctrl.current_pose().x;
                draki_runtime::anim_debug::reset_anim_debug();
                draki_runtime::anim_debug::trigger_anim_replay();
                let replay_active = dbg_ctrl.tick(dbg_cfg, 0.0);
                let replay_x = dbg_ctrl.current_pose().x;

                self.interactive_debug = Some(InteractiveDebugOutputs {
                    hover_triggered,
                    hover_pose,
                    expected_hover,
                    tap_triggered,
                    tap_pose,
                    expected_tap,
                    release_to_hover,
                    release_hover_pose,
                    hover_while_pressed_changed,
                    pose_after_hover_while_pressed,
                    clear_triggered,
                    cleared_pose,
                    delay_mid_active,
                    delay_mid_pose,
                    delay_peak_x,
                    delay_high_excursions,
                    delay_settled,
                    delay_final_pose,
                    delay_expected_initial: rep_cfg.initial,
                    mounted_active,
                    interactive_active,
                    exit_triggered,
                    mounted_exiting,
                    interactive_exiting,
                    hover_during_exit_rejected,
                    mounted_exited,
                    exited_phase,
                    scaled_active,
                    scaled_x,
                    paused_active,
                    paused_x,
                    scrubbed_x,
                    replay_active,
                    replay_x,
                });
            }
            "while_tap overrides while_hover and clear_pointer restores base target" => {
                let out = self
                    .interactive_debug
                    .as_ref()
                    .expect("interactive/debug executed");
                assert!(out.hover_triggered);
                assert!(out.hover_pose.approx_eq(out.expected_hover));
                assert!(out.tap_triggered);
                assert!(out.tap_pose.approx_eq(out.expected_tap));
                assert!(out.release_to_hover);
                assert!(out.release_hover_pose.approx_eq(out.expected_hover));
                assert!(!out.hover_while_pressed_changed);
                assert!(
                    out.pose_after_hover_while_pressed
                        .approx_eq(out.expected_tap)
                );
                assert!(out.clear_triggered);
                assert!(out.cleared_pose.approx_eq(MotionPose::IDENTITY));
            }
            "delayed reverse repeat holds during delay then completes exact cycles back to initial" =>
            {
                let out = self
                    .interactive_debug
                    .as_ref()
                    .expect("interactive/debug executed");
                assert!(out.delay_mid_active);
                assert!(out.delay_mid_pose.approx_eq(out.delay_expected_initial));
                assert!(
                    out.delay_peak_x >= 99.9,
                    "expected outward leg to reach animate.x=100.0, peak was {}",
                    out.delay_peak_x
                );
                assert_eq!(
                    out.delay_high_excursions, 1,
                    "repeat=1 with reverse=true must visit the animate endpoint exactly once"
                );
                assert!(out.delay_settled);
                assert!(out.delay_final_pose.approx_eq(out.delay_expected_initial));
            }
            "unmount_on_exit blocks interaction during Exiting, unmounts on Exited, and obeys anim_debug controls" =>
            {
                let out = self
                    .interactive_debug
                    .as_ref()
                    .expect("interactive/debug executed");
                assert!(out.mounted_active && out.interactive_active);
                assert!(out.exit_triggered);
                assert!(out.mounted_exiting && !out.interactive_exiting);
                assert!(out.hover_during_exit_rejected);
                assert!(!out.mounted_exited);
                assert_eq!(out.exited_phase, MotionPhase::Exited);

                assert!(out.scaled_active);
                assert!((out.scaled_x - 25.0).abs() < 1e-3);
                assert!(!out.paused_active);
                assert!((out.paused_x - 25.0).abs() < 1e-3);
                assert!((out.scrubbed_x - 75.0).abs() < 1e-3);
                assert!(out.replay_active);
                assert!((out.replay_x - 0.0).abs() < 1e-3);
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_motion_rust() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_motion_and_chart.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<MotionWorld>(&feature, "motion-rs", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 6, "expected 6 @motion-rs scenarios");
}
