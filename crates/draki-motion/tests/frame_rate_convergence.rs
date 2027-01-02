//! Deterministic 60Hz/120Hz/240Hz spring convergence, pathological `dt` resilience,
//! clamped-domain termination, and reduced-motion immediate-settle guarantees.

use std::sync::{Mutex, MutexGuard};

use draki_motion::{
    ChannelTolerance, DecayParams, LINEAR_CURVE, LayoutDelta, LayoutRect, LayoutTracker,
    MotionConfig, MotionController, MotionPhase, MotionPose, MotionVelocity, SharedLayoutRegistry,
    SpringParams, TransitionDriver, is_reduced_motion, set_reduced_motion, spring_from_bounce,
};

struct GlobalMotionGuard {
    _guard: MutexGuard<'static, ()>,
}

impl GlobalMotionGuard {
    fn lock() -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        SharedLayoutRegistry::clear();
        draki_runtime::anim_debug::reset_anim_debug();
        set_reduced_motion(false);
        Self { _guard: guard }
    }
}

impl Drop for GlobalMotionGuard {
    fn drop(&mut self) {
        set_reduced_motion(false);
        SharedLayoutRegistry::clear();
        draki_runtime::anim_debug::reset_anim_debug();
    }
}

fn assert_pose_finite(pose: MotionPose) {
    assert!(
        pose.x.is_finite()
            && pose.y.is_finite()
            && pose.scale_x.is_finite()
            && pose.scale_y.is_finite()
            && pose.rotate.is_finite()
            && pose.opacity.is_finite()
            && (0.0..=1.0).contains(&pose.opacity)
            && pose.scale_x >= 0.001
            && pose.scale_y >= 0.001
            && pose.width.is_none_or(|w| w.is_finite() && w >= 0.0)
            && pose.height.is_none_or(|h| h.is_finite() && h >= 0.0),
        "non-finite or out-of-domain pose: {pose:?}"
    );
}

fn assert_velocity_finite(vel: MotionVelocity) {
    assert!(
        vel.x.is_finite()
            && vel.y.is_finite()
            && vel.scale_x.is_finite()
            && vel.scale_y.is_finite()
            && vel.rotate.is_finite()
            && vel.opacity.is_finite()
            && vel.width.is_finite()
            && vel.height.is_finite(),
        "non-finite velocity: {vel:?}"
    );
}

fn assert_poses_close(a: MotionPose, b: MotionPose, px_eps: f32, unit_eps: f32, ctx: &str) {
    let opt_close = |lhs: Option<f32>, rhs: Option<f32>| match (lhs, rhs) {
        (Some(u), Some(v)) => (u - v).abs() <= px_eps,
        (None, None) => true,
        _ => false,
    };
    assert!(
        (a.x - b.x).abs() <= px_eps
            && (a.y - b.y).abs() <= px_eps
            && (a.rotate - b.rotate).abs() <= px_eps
            && (a.scale_x - b.scale_x).abs() <= unit_eps
            && (a.scale_y - b.scale_y).abs() <= unit_eps
            && (a.opacity - b.opacity).abs() <= unit_eps
            && opt_close(a.width, b.width)
            && opt_close(a.height, b.height),
        "{ctx}: pose drift {a:?} vs {b:?}"
    );
}

struct RateRun {
    frames: usize,
    settle_secs: f32,
    max_x: f32,
    min_x: f32,
    monotonic_x: bool,
    pose_at_100ms: MotionPose,
    final_pose: MotionPose,
}

fn run_spring_at_rate(cfg: MotionConfig, hz: u32, max_secs: f32) -> RateRun {
    let dt = 1.0 / (hz as f32);
    let max_frames = ((max_secs * hz as f32).ceil() as usize).max(1);
    let sample_100ms_frames = ((0.10 * hz as f32).round() as usize).max(1);

    let mut ctrl = MotionController::new(cfg, true);
    let mut prev_x = ctrl.current_pose().x;
    let mut max_x = prev_x;
    let mut min_x = prev_x;
    let mut monotonic_x = true;
    let mut pose_at_100ms = ctrl.current_pose();
    let mut settled_at = None;

    for frame in 1..=max_frames {
        let running = ctrl.tick(cfg, dt);
        let pose = ctrl.current_pose();
        assert_pose_finite(pose);
        assert_velocity_finite(ctrl.velocity());

        if pose.x < prev_x - 1e-4 {
            monotonic_x = false;
        }
        prev_x = pose.x;
        max_x = max_x.max(pose.x);
        min_x = min_x.min(pose.x);

        if frame == sample_100ms_frames {
            pose_at_100ms = pose;
        }
        if !running {
            settled_at = Some(frame);
            break;
        }
    }

    let frames = settled_at.unwrap_or_else(|| {
        panic!(
            "spring {:?} failed to settle within {max_frames} frames at {hz}Hz (pose={:?}, vel={:?})",
            cfg.driver,
            ctrl.current_pose(),
            ctrl.velocity()
        )
    });
    assert!(!ctrl.is_animating());
    assert_eq!(ctrl.velocity(), MotionVelocity::ZERO);
    assert_eq!(ctrl.phase(), MotionPhase::Active);
    // Subsequent ticks at the same refresh rate must remain completely idle.
    for _ in 0..8 {
        assert!(!ctrl.tick(cfg, dt));
    }

    RateRun {
        frames,
        settle_secs: frames as f32 * dt,
        max_x,
        min_x,
        monotonic_x,
        pose_at_100ms,
        final_pose: ctrl.current_pose(),
    }
}

#[test]
fn springs_converge_consistently_across_60hz_120hz_240hz_and_vrr() {
    let _g = GlobalMotionGuard::lock();

    let initial = MotionPose {
        x: 0.0,
        y: -40.0,
        scale_x: 0.85,
        scale_y: 0.85,
        rotate: -15.0,
        opacity: 0.0,
        width: Some(48.0),
        height: Some(32.0),
    };
    let animate = MotionPose {
        x: 200.0,
        y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate: 0.0,
        opacity: 1.0,
        width: Some(224.0),
        height: Some(96.0),
    };

    let regimes = [
        ("sidebar", SpringParams::SIDEBAR, true, false),
        ("snappy", SpringParams::SNAPPY, true, false),
        ("smooth", SpringParams::SMOOTH, true, false),
        ("bouncy", SpringParams::BOUNCY, true, true),
        (
            "critical_bounce_0",
            spring_from_bounce(0.0, 0.35),
            false,
            false,
        ),
        (
            "overdamped_bounce_neg",
            spring_from_bounce(-0.55, 0.40),
            false,
            false,
        ),
        (
            "underdamped_bounce_pos",
            spring_from_bounce(0.45, 0.40),
            true,
            true,
        ),
    ];

    for (label, spring, may_overshoot, must_overshoot) in regimes {
        let cfg = MotionConfig {
            initial,
            animate,
            driver: TransitionDriver::Spring(spring),
            ..MotionConfig::default()
        };

        let r60 = run_spring_at_rate(cfg, 60, 2.5);
        let r120 = run_spring_at_rate(cfg, 120, 2.5);
        let r240 = run_spring_at_rate(cfg, 240, 2.5);

        assert!(r60.final_pose.approx_eq(animate), "{label} 60Hz final pose");
        assert!(
            r120.final_pose.approx_eq(animate),
            "{label} 120Hz final pose"
        );
        assert!(
            r240.final_pose.approx_eq(animate),
            "{label} 240Hz final pose"
        );

        // Simulated wall-clock settle time must stay invariant across 60/120/240Hz within ~2.5 60Hz frames.
        assert!(
            (r120.settle_secs - r60.settle_secs).abs() <= 0.045,
            "{label} settle time drifted between 60Hz ({:.4}s, {}f) and 120Hz ({:.4}s, {}f)",
            r60.settle_secs,
            r60.frames,
            r120.settle_secs,
            r120.frames,
        );
        assert!(
            (r240.settle_secs - r120.settle_secs).abs() <= 0.030,
            "{label} settle time drifted between 120Hz ({:.4}s, {}f) and 240Hz ({:.4}s, {}f)",
            r120.settle_secs,
            r120.frames,
            r240.settle_secs,
            r240.frames,
        );

        // Mid-flight trajectories at t = 100ms must agree closely across ALL 8 channels at 60/120/240Hz.
        assert_poses_close(
            r60.pose_at_100ms,
            r120.pose_at_100ms,
            0.05,
            0.002,
            &format!("{label} 100ms 60Hz vs 120Hz"),
        );
        assert_poses_close(
            r120.pose_at_100ms,
            r240.pose_at_100ms,
            0.05,
            0.002,
            &format!("{label} 100ms 120Hz vs 240Hz"),
        );

        for (hz, run) in [(60, &r60), (120, &r120), (240, &r240)] {
            assert!(
                run.min_x >= -1e-3 && run.max_x <= 330.0,
                "{label} at {hz}Hz diverged outside physical bounds: min={} max={}",
                run.min_x,
                run.max_x
            );
            if !may_overshoot {
                assert!(
                    run.monotonic_x && run.max_x <= animate.x + 1e-2,
                    "{label} at {hz}Hz must not overshoot: max_x={} monotonic={}",
                    run.max_x,
                    run.monotonic_x
                );
            }
            if must_overshoot {
                assert!(
                    run.max_x > animate.x + 5.0,
                    "{label} at {hz}Hz expected underdamped overshoot, got max_x={}",
                    run.max_x
                );
            }
        }
        assert!(
            (r60.max_x - r240.max_x).abs() < 1.0,
            "{label} peak overshoot diverged between 60Hz ({}) and 240Hz ({})",
            r60.max_x,
            r240.max_x
        );

        // Variable refresh-rate cadence (ProMotion 90Hz..240Hz jitter) must also converge with invariant timing.
        let vrr_dts = [
            1.0_f32 / 240.0,
            1.0 / 165.0,
            1.0 / 120.0,
            1.0 / 90.0,
            1.0 / 240.0,
            1.0 / 144.0,
        ];
        let mut vrr_ctrl = MotionController::new(cfg, true);
        let mut vrr_settled = false;
        let mut vrr_elapsed = 0.0_f32;
        let mut vrr_prev_x = vrr_ctrl.current_pose().x;
        let mut vrr_max_x = vrr_prev_x;
        let mut vrr_monotonic_x = true;
        for step in 0..480 {
            let dt = vrr_dts[step % vrr_dts.len()];
            vrr_elapsed += dt;
            let running = vrr_ctrl.tick(cfg, dt);
            let pose = vrr_ctrl.current_pose();
            assert_pose_finite(pose);
            assert_velocity_finite(vrr_ctrl.velocity());
            if pose.x < vrr_prev_x - 1e-4 {
                vrr_monotonic_x = false;
            }
            vrr_prev_x = pose.x;
            vrr_max_x = vrr_max_x.max(pose.x);
            if !running {
                vrr_settled = true;
                break;
            }
        }
        assert!(vrr_settled, "{label} failed to settle under VRR cadence");
        assert!(vrr_ctrl.current_pose().approx_eq(animate));
        assert!(
            (vrr_elapsed - r120.settle_secs).abs() <= 0.045,
            "{label} VRR settle time ({vrr_elapsed:.4}s) drifted from 120Hz ({:.4}s)",
            r120.settle_secs
        );
        if !may_overshoot {
            assert!(
                vrr_monotonic_x && vrr_max_x <= animate.x + 1e-2,
                "{label} under VRR must not overshoot: max_x={vrr_max_x} monotonic={vrr_monotonic_x}"
            );
        }
        if must_overshoot {
            assert!(
                vrr_max_x > animate.x + 5.0,
                "{label} under VRR expected overshoot, got max_x={vrr_max_x}"
            );
        }
    }
}

#[test]
fn clamped_domain_boundaries_and_degenerate_tolerances_settle_in_finite_frames_at_240hz() {
    let _g = GlobalMotionGuard::lock();
    let dt_240 = 1.0_f32 / 240.0;

    // 1. Exit animation scaling down to `scale = 0.0` (clamped at MIN_SCALE = 0.001) and
    // collapsing `width: 240 -> 0`, `opacity: 1 -> 0` must terminate cleanly and unmount.
    for spring in [
        SpringParams::SMOOTH,
        SpringParams::SIDEBAR,
        SpringParams::SNAPPY,
        SpringParams::BOUNCY,
    ] {
        let exit_cfg = MotionConfig {
            initial: MotionPose {
                scale_x: 0.0,
                scale_y: 0.0,
                opacity: 0.0,
                width: Some(0.0),
                ..MotionPose::IDENTITY
            },
            animate: MotionPose {
                scale_x: 1.0,
                scale_y: 1.0,
                opacity: 1.0,
                width: Some(240.0),
                ..MotionPose::IDENTITY
            },
            exit: Some(MotionPose {
                scale_x: 0.0,
                scale_y: 0.0,
                opacity: 0.0,
                width: Some(0.0),
                ..MotionPose::IDENTITY
            }),
            driver: TransitionDriver::Spring(spring),
            unmount_on_exit: true,
            ..MotionConfig::default()
        };

        let mut ctrl = MotionController::new(exit_cfg, true);
        let mut entered = false;
        for _ in 0..360 {
            if !ctrl.tick(exit_cfg, dt_240) {
                entered = true;
                break;
            }
        }
        assert!(entered, "enter failed at 240Hz for {spring:?}");
        assert_eq!(ctrl.phase(), MotionPhase::Active);

        assert!(ctrl.set_active_when(exit_cfg, false));
        assert_eq!(ctrl.phase(), MotionPhase::Exiting);
        let mut exit_frames = 0;
        for frame in 1..=360 {
            if !ctrl.tick(exit_cfg, dt_240) {
                exit_frames = frame;
                break;
            }
        }
        assert!(
            exit_frames > 0 && exit_frames <= 240,
            "scale=0 / width=0 / opacity=0 exit failed to settle promptly at 240Hz ({exit_frames}f) for {spring:?}"
        );
        assert_eq!(ctrl.phase(), MotionPhase::Exited);
        assert!(!ctrl.is_mounted(exit_cfg));
        assert!(!ctrl.is_animating());
        assert_eq!(ctrl.current_pose().scale_x, 0.001);
        assert_eq!(ctrl.current_pose().scale_y, 0.001);
        assert_eq!(ctrl.current_pose().opacity, 0.0);
        assert_eq!(ctrl.current_pose().width, Some(0.0));
        assert_eq!(ctrl.velocity(), MotionVelocity::ZERO);
    }

    // 2. Zero / negative / NaN tolerances and huge coordinates (where 1 f32 ULP = 0.25 > 0.08)
    // must never trap 240Hz stepping in an endless sub-ULP jitter loop.
    let zero_tol_spring = SpringParams {
        stiffness: 380.0,
        damping: 36.0,
        mass: 1.0,
        rest_delta: 0.0,
        rest_speed: -1.0,
    };
    let huge_cfg = MotionConfig {
        initial: MotionPose::transform(2_000_000.0, 0.0, 1.0),
        animate: MotionPose::transform(2_000_200.0, 0.0, 1.0),
        driver: TransitionDriver::Spring(zero_tol_spring),
        ..MotionConfig::default()
    };
    let mut huge_ctrl = MotionController::new(huge_cfg, true);
    let mut huge_settled = false;
    for _ in 0..480 {
        if !huge_ctrl.tick(huge_cfg, dt_240) {
            huge_settled = true;
            break;
        }
    }
    assert!(
        huge_settled,
        "large-coordinate / zero-tolerance spring must settle at 240Hz"
    );
    assert_eq!(huge_ctrl.current_pose().x, 2_000_200.0);

    // 3. Non-positive spring stiffness / damping / mass and zero-rest_speed decay settle safely.
    for bad_spring in [
        SpringParams::new(0.0, 30.0, 1.0),
        SpringParams::new(300.0, 0.0, 1.0),
        SpringParams::new(300.0, -5.0, 1.0),
        SpringParams::new(300.0, 30.0, 0.0),
    ] {
        let (p, v, done) = bad_spring.step_scalar(
            10.0,
            100.0,
            5.0,
            dt_240,
            ChannelTolerance::new(f32::NAN, 0.0),
        );
        assert!(done && p == 100.0 && v == 0.0);
    }

    // Near-floor interior target under BOUNCY spring + mixed Some/None dimensions:
    // must hit min bounds (width=0, opacity=0, scale_x=0.001) on undershoot, take the
    // unsettled clamp rebound branch, snap mixed None<->Some height, and converge to target.
    let rebound_cfg = MotionConfig {
        initial: MotionPose {
            scale_x: 1.0,
            opacity: 1.0,
            width: Some(240.0),
            height: None,
            ..MotionPose::IDENTITY
        },
        animate: MotionPose {
            scale_x: 0.02,
            opacity: 0.04,
            width: Some(6.0),
            height: Some(80.0),
            ..MotionPose::IDENTITY
        },
        exit: Some(MotionPose {
            width: None,
            height: None,
            ..MotionPose::IDENTITY
        }),
        driver: TransitionDriver::Spring(SpringParams::BOUNCY),
        ..MotionConfig::default()
    };
    let mut rebound_ctrl = MotionController::new(rebound_cfg, true);
    let mut min_w = f32::INFINITY;
    let mut min_op = f32::INFINITY;
    let mut min_sx = f32::INFINITY;
    let mut rebound_settled = false;
    for _ in 0..360 {
        let running = rebound_ctrl.tick(rebound_cfg, dt_240);
        let p = rebound_ctrl.current_pose();
        assert_pose_finite(p);
        min_w = min_w.min(p.width.unwrap());
        min_op = min_op.min(p.opacity);
        min_sx = min_sx.min(p.scale_x);
        if !running {
            rebound_settled = true;
            break;
        }
    }
    assert!(
        rebound_settled,
        "near-floor rebound spring failed to settle at 240Hz"
    );
    assert_eq!(min_w, 0.0, "expected width undershoot to clamp at 0.0");
    assert_eq!(min_op, 0.0, "expected opacity undershoot to clamp at 0.0");
    assert_eq!(
        min_sx, 0.001,
        "expected scale_x undershoot to clamp at MIN_SCALE"
    );
    assert!(rebound_ctrl.current_pose().approx_eq(rebound_cfg.animate));
    assert_eq!(rebound_ctrl.current_pose().height, Some(80.0));
    assert!(rebound_ctrl.set_active_when(rebound_cfg, false));
    for _ in 0..360 {
        if !rebound_ctrl.tick(rebound_cfg, dt_240) {
            break;
        }
    }
    assert_eq!(rebound_ctrl.current_pose().width, None);
    assert_eq!(rebound_ctrl.current_pose().height, None);

    let zero_rest_decay = DecayParams {
        time_constant: 0.1,
        rest_speed: 0.0,
    };
    let expected_decay_target = zero_rest_decay.projected_target(0.0, 100.0);
    let (mut dpos, mut dvel, mut ddone) = (0.0_f32, 100.0_f32, false);
    for _ in 0..600 {
        let (np, nv, done) = zero_rest_decay.step_scalar(dpos, dvel, dt_240);
        dpos = np;
        dvel = nv;
        if done {
            ddone = true;
            break;
        }
    }
    assert!(
        ddone && dvel == 0.0 && (dpos - expected_decay_target).abs() < 1e-3,
        "expected zero-rest_speed decay to settle at {expected_decay_target}, got pos={dpos} vel={dvel} done={ddone}"
    );
}

#[test]
fn pathological_dt_zero_nan_inf_negative_and_1s_hitch_never_poison_or_diverge() {
    let _g = GlobalMotionGuard::lock();

    let spring_cfg = MotionConfig {
        initial: MotionPose {
            x: 0.0,
            y: 20.0,
            scale_x: 0.85,
            scale_y: 0.85,
            opacity: 0.0,
            width: Some(48.0),
            ..MotionPose::IDENTITY
        },
        animate: MotionPose {
            x: 180.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            opacity: 1.0,
            width: Some(224.0),
            ..MotionPose::IDENTITY
        },
        driver: TransitionDriver::Spring(SpringParams::BOUNCY),
        layout: true,
        ..MotionConfig::default()
    };

    let tween_cfg = MotionConfig {
        driver: TransitionDriver::Tween {
            duration: 2.5,
            curve: &LINEAR_CURVE,
        },
        ..spring_cfg
    };

    for cfg in [spring_cfg, tween_cfg] {
        let mut ctrl = MotionController::new(cfg, true);
        assert!(!ctrl.observe_layout(cfg, LayoutRect::new(0.0, 0.0, 120.0, 40.0)));
        assert!(ctrl.observe_layout(cfg, LayoutRect::new(100.0, 20.0, 180.0, 40.0)));

        // Advance two normal 120Hz frames so both pose and velocity are non-zero mid-flight.
        assert!(ctrl.tick(cfg, 1.0 / 120.0));
        assert!(ctrl.tick(cfg, 1.0 / 120.0));
        let snapshot_pose = ctrl.current_pose();
        let snapshot_vel = ctrl.velocity();
        let snapshot_flip = ctrl.layout_delta();

        // dt = 0, -0, negative, NaN, and -Inf must return cleanly with zero state corruption.
        for noop_dt in [0.0_f32, -0.0, -0.25, f32::NAN, f32::NEG_INFINITY] {
            assert!(
                ctrl.tick(cfg, noop_dt),
                "in-flight controller must remain active on dt={noop_dt:?}"
            );
            assert_pose_finite(ctrl.current_pose());
            assert_velocity_finite(ctrl.velocity());
            assert_eq!(ctrl.current_pose(), snapshot_pose);
            assert_eq!(ctrl.velocity(), snapshot_vel);
            assert_eq!(ctrl.layout_delta(), snapshot_flip);
        }

        // Inject a severe 1.0s frame hitch followed by +Inf while BOTH spring and tween remain active.
        let hitch_running = ctrl.tick(cfg, 1.0);
        assert!(
            hitch_running,
            "both BOUNCY spring (clamped to 0.25s) and 2.5s tween must remain active after 1.0s hitch"
        );
        assert_pose_finite(ctrl.current_pose());
        assert_velocity_finite(ctrl.velocity());
        assert!(
            ctrl.current_pose().x >= 0.0 && ctrl.current_pose().x <= 260.0,
            "1.0s hitch caused spring/tween explosion: {:?}",
            ctrl.current_pose()
        );

        let inf_running = ctrl.tick(cfg, f32::INFINITY);
        assert_pose_finite(ctrl.current_pose());
        assert_velocity_finite(ctrl.velocity());
        if matches!(cfg.driver, TransitionDriver::Tween { .. }) {
            // 2/120s + 1.0s hitch + 1.0s clamped(+Inf) = 2.0167s < 2.5s duration -> x ~= 145.2, still active.
            assert!(
                inf_running && ctrl.current_pose().x > 140.0 && ctrl.current_pose().x < 150.0,
                "+Inf dt on active tween must clamp to MAX_FRAME_DT (1.0s), got running={inf_running} pose={:?}",
                ctrl.current_pose()
            );
        }

        // Resume 120Hz stepping and verify clean finite convergence to exact target & FLIP identity.
        let mut settled = !ctrl.is_animating();
        for _ in 0..240 {
            if !ctrl.tick(cfg, 1.0 / 120.0) {
                settled = true;
                break;
            }
            assert_pose_finite(ctrl.current_pose());
        }
        assert!(settled, "failed to converge after 1.0s/+Inf hitches");
        assert!(ctrl.current_pose().approx_eq(cfg.animate));
        assert!(ctrl.layout_delta().is_identity());
        assert_eq!(ctrl.velocity(), MotionVelocity::ZERO);
    }

    // Non-finite config.delay (`NaN` / `+Inf` / negative) must sanitize to 0.0 rather than hanging.
    for bad_delay in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -2.0] {
        let delayed_cfg = MotionConfig {
            delay: bad_delay,
            layout: false,
            ..spring_cfg
        };
        let mut ctrl = MotionController::new(delayed_cfg, true);
        let mut done = false;
        for _ in 0..240 {
            if !ctrl.tick(delayed_cfg, 1.0 / 120.0) {
                done = true;
                break;
            }
        }
        assert!(
            done && ctrl.current_pose().approx_eq(delayed_cfg.animate),
            "bad delay {bad_delay:?} prevented convergence"
        );
    }
}

#[test]
fn reduced_motion_settles_immediately_across_mount_retarget_midflight_and_flip() {
    let _g = GlobalMotionGuard::lock();
    assert!(!is_reduced_motion());

    let hover_pose = MotionPose {
        x: 0.0,
        y: -4.0,
        scale_x: 1.05,
        scale_y: 1.05,
        width: Some(232.0),
        ..MotionPose::IDENTITY
    };
    let tap_pose = MotionPose {
        x: 0.0,
        y: 2.0,
        scale_x: 0.96,
        scale_y: 0.96,
        width: Some(220.0),
        ..MotionPose::IDENTITY
    };
    let exit_pose = MotionPose {
        opacity: 0.0,
        width: Some(0.0),
        ..MotionPose::IDENTITY
    };
    let cfg = MotionConfig {
        initial: MotionPose {
            x: -32.0,
            opacity: 0.0,
            width: Some(48.0),
            ..MotionPose::IDENTITY
        },
        animate: MotionPose {
            x: 0.0,
            opacity: 1.0,
            width: Some(224.0),
            ..MotionPose::IDENTITY
        },
        exit: Some(exit_pose),
        while_hover: Some(hover_pose),
        while_tap: Some(tap_pose),
        driver: TransitionDriver::Spring(SpringParams::BOUNCY),
        delay: 0.4,
        repeat: -1,
        reverse: true,
        unmount_on_exit: true,
        layout: true,
        layout_id: Some("reduced-motion-pill"),
        ..MotionConfig::default()
    };

    // 1. Global reduced motion active on mount: even delayed infinite-repeat springs settle in 0 frames.
    set_reduced_motion(true);
    assert!(is_reduced_motion());

    let mut ctrl = MotionController::new(cfg, true);
    assert!(ctrl.reduced_motion());
    assert!(!ctrl.is_animating());
    assert_eq!(ctrl.phase(), MotionPhase::Active);
    assert!(ctrl.current_pose().approx_eq(cfg.animate));
    assert!(!ctrl.tick(cfg, 1.0 / 120.0));

    // Interactive hover/tap & pointer clear snap immediately without scheduling intermediate frames.
    assert!(ctrl.set_hovered(cfg, true));
    assert_eq!(ctrl.phase(), MotionPhase::Interactive);
    assert!(ctrl.current_pose().approx_eq(hover_pose));
    assert!(!ctrl.is_animating());
    assert!(!ctrl.tick(cfg, 1.0 / 120.0));

    assert!(ctrl.set_pressed(cfg, true));
    assert!(ctrl.current_pose().approx_eq(tap_pose));
    assert!(!ctrl.is_animating());

    assert!(ctrl.clear_pointer(cfg));
    assert_eq!(ctrl.phase(), MotionPhase::Active);
    assert!(ctrl.current_pose().approx_eq(cfg.animate));
    assert!(!ctrl.is_animating());

    // FLIP layout observation records shared bounds in SharedLayoutRegistry without starting a spring.
    let r1 = LayoutRect::new(10.0, 10.0, 100.0, 36.0);
    let r2 = LayoutRect::new(160.0, 40.0, 180.0, 36.0);
    assert!(!ctrl.observe_layout(cfg, r1));
    assert!(!ctrl.observe_layout(cfg, r2));
    assert_eq!(ctrl.layout_delta(), LayoutDelta::IDENTITY);
    assert_eq!(SharedLayoutRegistry::last("reduced-motion-pill"), Some(r2));

    // Exit with `unmount_on_exit: true` snaps directly to Exited & unmounted in 0 frames.
    assert!(ctrl.set_active_when(cfg, false));
    assert_eq!(ctrl.phase(), MotionPhase::Exited);
    assert!(!ctrl.is_mounted(cfg));
    assert!(!ctrl.is_animating());
    assert!(ctrl.current_pose().approx_eq(exit_pose));
    assert!(!ctrl.tick(cfg, 1.0 / 120.0));

    // 2. Disabling reduced motion restores normal 120Hz spring physics; enabling mid-flight snaps cleanly.
    set_reduced_motion(false);
    let single_shot_cfg = MotionConfig {
        delay: 0.0,
        repeat: 0,
        ..cfg
    };
    let mut mid_ctrl = MotionController::new(single_shot_cfg, true);
    for _ in 0..4 {
        assert!(mid_ctrl.tick(single_shot_cfg, 1.0 / 120.0));
    }
    let mid_w = mid_ctrl.current_pose().width.unwrap();
    assert!(mid_w > 50.0 && mid_w < 220.0 && mid_ctrl.velocity().width > 50.0);

    // Per-controller reduced-motion toggle snaps mid-flight spring + velocity immediately.
    let mut local_ctrl = mid_ctrl.clone();
    assert!(local_ctrl.set_reduced_motion(single_shot_cfg, true));
    assert!(local_ctrl.current_pose().approx_eq(single_shot_cfg.animate));
    assert_eq!(local_ctrl.velocity(), MotionVelocity::ZERO);
    assert_eq!(local_ctrl.phase(), MotionPhase::Active);
    assert!(!local_ctrl.is_animating());
    assert!(!local_ctrl.tick(single_shot_cfg, 1.0 / 120.0));

    // Global reduced-motion toggle mid-flight snaps on the very next tick and halts frame scheduling.
    let mut tracker = LayoutTracker::new();
    let _ = tracker.observe(r1, None);
    assert!(tracker.observe(r2, None));
    assert!(tracker.is_animating());

    set_reduced_motion(true);
    assert!(!mid_ctrl.tick(single_shot_cfg, 1.0 / 120.0));
    assert!(mid_ctrl.current_pose().approx_eq(single_shot_cfg.animate));
    assert_eq!(mid_ctrl.velocity(), MotionVelocity::ZERO);
    assert_eq!(mid_ctrl.phase(), MotionPhase::Active);
    assert!(!mid_ctrl.is_animating());

    assert!(!tracker.tick(SpringParams::SIDEBAR, 1.0 / 120.0));
    assert_eq!(tracker.delta(), LayoutDelta::IDENTITY);
    assert!(!tracker.is_animating());

    // 3. Finite odd reverse-repeat (`repeat: 1, reverse: true`) and keyframe tracks settle to
    // identical final resting poses whether mounted under reduced motion or snapped mid-flight.
    static REDUCED_KF: [MotionPose; 65] = {
        let mut arr = [MotionPose::IDENTITY; 65];
        let mut i = 0;
        while i < 65 {
            arr[i].x = i as f32 * 2.0;
            i += 1;
        }
        arr
    };
    let odd_rev_cfg = MotionConfig {
        initial: MotionPose::transform(12.0, 0.0, 1.0),
        animate: MotionPose::transform(120.0, 0.0, 1.0),
        driver: TransitionDriver::Spring(SpringParams::SNAPPY),
        repeat: 1,
        reverse: true,
        ..MotionConfig::default()
    };
    let kf_cfg = MotionConfig {
        initial: REDUCED_KF[0],
        animate: MotionPose::transform(999.0, 0.0, 1.0),
        keyframes: Some(&REDUCED_KF),
        ..MotionConfig::default()
    };

    set_reduced_motion(true);
    let mounted_odd = MotionController::new(odd_rev_cfg, true);
    let mounted_kf = MotionController::new(kf_cfg, true);
    assert!(mounted_odd.current_pose().approx_eq(odd_rev_cfg.initial));
    assert!(mounted_kf.current_pose().approx_eq(REDUCED_KF[64]));

    set_reduced_motion(false);
    let mut mid_odd = MotionController::new(odd_rev_cfg, true);
    let mut mid_kf = MotionController::new(kf_cfg, true);
    assert!(mid_odd.tick(odd_rev_cfg, 1.0 / 120.0));
    assert!(mid_kf.tick(kf_cfg, 1.0 / 120.0));
    set_reduced_motion(true);
    assert!(!mid_odd.tick(odd_rev_cfg, 1.0 / 120.0));
    assert!(!mid_kf.tick(kf_cfg, 1.0 / 120.0));
    assert!(mid_odd.current_pose().approx_eq(odd_rev_cfg.initial));
    assert!(mid_kf.current_pose().approx_eq(REDUCED_KF[64]));
}
