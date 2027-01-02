//! Deterministic thread-local allocation budget and capacity eviction tests for `draki-motion`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::{Mutex, MutexGuard};

use draki_motion::layout::MAX_SHARED_LAYOUT_ENTRIES;
use draki_motion::{
    LINEAR_CURVE, LayoutRect, LayoutTracker, MotionConfig, MotionController, MotionPhase,
    MotionPose, MotionVelocity, SharedLayoutRegistry, SpringParams, TransitionDriver,
    set_reduced_motion, spring_from_bounce,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn bump() {
    let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: forwards every allocation call verbatim to `System`; bookkeeping only mutates
// a `const`-initialized thread-local `Cell` without allocating.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: layout contract forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: layout contract forwarded unchanged to `System`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: pointer and layout originated from `System` via this allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: pointer and layout originated from `System` via this allocator.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn allocs_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.with(Cell::get);
    let out = black_box(f());
    let after = ALLOCS.with(Cell::get);
    (out, after - before)
}

#[test]
fn allocation_counter_detects_heap_use() {
    let (buf, allocs) = allocs_during(|| Vec::<u8>::with_capacity(black_box(32)));
    assert_eq!(buf.capacity(), 32);
    assert!(allocs >= 1, "CountingAlloc failed to observe alloc()");

    let (zbuf, zallocs) = allocs_during(|| vec![0u8; black_box(64)]);
    assert_eq!(zbuf.len(), 64);
    assert!(
        zallocs >= 1,
        "CountingAlloc failed to observe alloc_zeroed()"
    );

    let mut grow = Vec::<u8>::with_capacity(8);
    let (cap, reallocs) = allocs_during(|| {
        grow.reserve(black_box(256));
        grow.capacity()
    });
    assert!(cap >= 256);
    assert!(reallocs >= 1, "CountingAlloc failed to observe realloc()");
}

/// Serializes tests touching process-wide `SharedLayoutRegistry` or `anim_debug` state
/// and cleans both on drop so parallel test threads never interfere.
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

#[test]
fn motion_tick_spring_and_tween_zero_alloc() {
    let _g = GlobalMotionGuard::lock();

    let spring_cfg = MotionConfig {
        initial: MotionPose::transform(0.0, 0.0, 0.9),
        animate: MotionPose::transform(120.0, 40.0, 1.0),
        driver: TransitionDriver::Spring(SpringParams::SNAPPY),
        ..MotionConfig::default()
    };
    let tween_cfg = MotionConfig {
        initial: MotionPose::transform(0.0, 0.0, 0.9),
        animate: MotionPose::transform(120.0, 40.0, 1.0),
        driver: TransitionDriver::Tween {
            duration: 0.35,
            curve: &LINEAR_CURVE,
        },
        ..MotionConfig::default()
    };

    let mut spring_ctrl = MotionController::new(spring_cfg, true);
    let mut tween_ctrl = MotionController::new(tween_cfg, true);

    let ((spring_pose, tween_pose), allocs) = allocs_during(|| {
        for _ in 0..180 {
            spring_ctrl.tick(black_box(spring_cfg), black_box(1.0 / 60.0));
            tween_ctrl.tick(black_box(tween_cfg), black_box(1.0 / 60.0));
        }
        (spring_ctrl.current_pose(), tween_ctrl.current_pose())
    });

    assert_eq!(allocs, 0, "MotionController::tick allocated {allocs}x");
    assert!(spring_pose.approx_eq(spring_cfg.animate));
    assert!(tween_pose.approx_eq(tween_cfg.animate));
    assert_eq!(spring_ctrl.phase(), MotionPhase::Active);
    assert_eq!(tween_ctrl.phase(), MotionPhase::Active);
}

#[test]
fn spring_evaluate_pose_at_scrub_zero_alloc_and_o1() {
    let from = MotionPose {
        x: 0.0,
        y: -20.0,
        scale_x: 0.85,
        scale_y: 0.85,
        rotate: -12.0,
        opacity: 0.0,
        width: Some(48.0),
        height: Some(32.0),
    };
    let to = MotionPose {
        x: 240.0,
        y: 80.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate: 0.0,
        opacity: 1.0,
        width: Some(224.0),
        height: Some(96.0),
    };

    let springs = [
        SpringParams::SNAPPY,
        SpringParams::SIDEBAR,
        spring_from_bounce(0.0, 0.35),
        spring_from_bounce(-0.5, 0.4),
    ];
    let start_times = [0.0_f32, -1.0, f32::NEG_INFINITY, f32::NAN];
    let mid_times = [0.08_f32, 0.12];
    let end_times = [2.0_f32, 100.0, 1.0e9, f32::INFINITY];

    let ((), allocs) = allocs_during(|| {
        for spring in springs {
            for &t in &start_times {
                let (pose, settled) =
                    spring.evaluate_pose_at(black_box(from), black_box(to), black_box(t));
                assert!(!settled, "t={t:?} must not be settled");
                assert!(pose.approx_eq(from), "t={t:?} must return `from`");
            }
            for &t in &mid_times {
                let (pose, settled) =
                    spring.evaluate_pose_at(black_box(from), black_box(to), black_box(t));
                assert!(!settled, "t={t} must still be in flight");
                assert!(
                    pose.x.is_finite()
                        && pose.y.is_finite()
                        && pose.scale_x.is_finite()
                        && pose.scale_y.is_finite()
                        && pose.rotate.is_finite()
                        && (0.0..=1.0).contains(&pose.opacity)
                        && pose.width.is_some_and(|w| w > 48.0 && w.is_finite())
                        && pose.height.is_some_and(|h| h > 32.0 && h.is_finite()),
                    "unexpected mid-flight pose at t={t}: {pose:?}"
                );
            }
            for &t in &end_times {
                let (pose, settled) =
                    spring.evaluate_pose_at(black_box(from), black_box(to), black_box(t));
                assert!(settled, "t={t:?} must settle");
                assert!(pose.approx_eq(to), "t={t:?} must converge to `to`");
            }
        }
    });

    assert_eq!(allocs, 0, "evaluate_pose_at allocated {allocs}x");

    for spring in springs {
        let (eval_pose, eval_done) = spring.evaluate_pose_at(from, to, 0.12);
        let (step_pose, _, step_done) = spring.step_pose(from, to, MotionVelocity::ZERO, 0.12);
        assert_eq!(eval_done, step_done);
        assert!(eval_pose.approx_eq(step_pose));

        // Beyond MAX_STEP_DT (0.25s), O(1) evaluation at 0.30s matches two 0.15s steps
        // and does not clamp at 0.25s.
        let (eval_030, eval_030_done) = spring.evaluate_pose_at(from, to, 0.30);
        let (mid_pose, mid_vel, _) = spring.step_pose(from, to, MotionVelocity::ZERO, 0.15);
        let (two_step_030, _, two_step_done) = spring.step_pose(mid_pose, to, mid_vel, 0.15);
        let (clamped_030, _, _) = spring.step_pose(from, to, MotionVelocity::ZERO, 0.30);

        assert_eq!(eval_030_done, two_step_done);
        assert!((eval_030.x - two_step_030.x).abs() < 1e-2);
        assert!((eval_030.y - two_step_030.y).abs() < 1e-2);
        assert!((eval_030.width.unwrap() - two_step_030.width.unwrap()).abs() < 1e-2);
        assert!(
            (eval_030.x - clamped_030.x).abs() > 0.5,
            "evaluate_pose_at(0.30) must not clamp at MAX_STEP_DT (0.25)"
        );
    }

    // Unsettled ultra-long-period spring (w0 = 1e-6 rad/s, zeta = 1.0) at t = 500_000s
    // (2,000,000x MAX_STEP_DT): proves true closed-form O(1) evaluation without early-settle loop exit.
    let glacial = SpringParams::new(1.0, 2.0e6, 1.0e12);
    let ((glacial_pose, glacial_done), glacial_allocs) = allocs_during(|| {
        glacial.evaluate_pose_at(black_box(from), black_box(to), black_box(500_000.0))
    });
    let expected_glacial_x = 240.0 * (1.0 - 1.5 * (-0.5_f32).exp());
    assert!(
        !glacial_done,
        "glacial spring at w0*t = 0.5 must still be unsettled"
    );
    assert!(
        (glacial_pose.x - expected_glacial_x).abs() < 1e-2,
        "expected closed-form x={expected_glacial_x}, got {}",
        glacial_pose.x
    );
    assert_eq!(glacial_allocs, 0);
}

#[test]
fn layout_observe_steady_frame_zero_alloc() {
    let _g = GlobalMotionGuard::lock();

    let mut tracker = LayoutTracker::new();
    let steady_rect = LayoutRect::new(24.0, 48.0, 320.0, 180.0);
    assert!(!tracker.observe(steady_rect, Some("steady-budget-card")));
    assert_eq!(
        SharedLayoutRegistry::last("steady-budget-card"),
        Some(steady_rect)
    );

    // Clear the registry entry to verify steady-frame `observe` short-circuits before
    // locking `SHARED_BOUNDS` or re-recording unchanged bounds.
    assert!(SharedLayoutRegistry::remove("steady-budget-card"));

    let (any_started, allocs) = allocs_during(|| {
        let mut started = false;
        for _ in 0..120 {
            if tracker.observe(
                black_box(steady_rect),
                black_box(Some("steady-budget-card")),
            ) {
                started = true;
            }
        }
        started
    });

    assert!(!any_started);
    assert!(!tracker.is_animating());
    assert!(tracker.delta().is_identity());
    assert_eq!(
        allocs, 0,
        "steady-frame LayoutTracker::observe allocated {allocs}x"
    );
    assert_eq!(
        SharedLayoutRegistry::last("steady-budget-card"),
        None,
        "steady-frame fast path must not touch SharedLayoutRegistry when rect is unchanged"
    );

    // Moving the element must take the full path, start a FLIP animation, and update the registry.
    let moved_rect = LayoutRect::new(124.0, 48.0, 320.0, 180.0);
    assert!(tracker.observe(moved_rect, Some("steady-budget-card")));
    assert!(tracker.is_animating());
    assert_eq!(
        SharedLayoutRegistry::last("steady-budget-card"),
        Some(moved_rect)
    );

    let (settled, tick_allocs) = allocs_during(|| {
        for _ in 0..240 {
            if !tracker.tick(black_box(SpringParams::SIDEBAR), black_box(1.0 / 60.0)) {
                return true;
            }
        }
        false
    });
    assert!(settled);
    assert!(tracker.delta().is_identity());
    assert_eq!(
        tick_allocs, 0,
        "active LayoutTracker::tick allocated {tick_allocs}x"
    );
}

#[test]
fn shared_layout_eviction_correctness_at_capacity() {
    let _g = GlobalMotionGuard::lock();

    for idx in 0..MAX_SHARED_LAYOUT_ENTRIES {
        let key = format!("cap-card-{idx:04}");
        let rect = LayoutRect::new(idx as f32, 10.0, 64.0, 32.0);
        assert_eq!(SharedLayoutRegistry::record(&key, rect), None);
    }
    assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);

    // Refresh 0000 and 0002 so 0001 becomes oldest; peek 0001 (must not refresh); remove 0003.
    let refreshed_0 = LayoutRect::new(5000.0, 10.0, 64.0, 32.0);
    let refreshed_2 = LayoutRect::new(5002.0, 10.0, 64.0, 32.0);
    assert_eq!(
        SharedLayoutRegistry::record("cap-card-0000", refreshed_0),
        Some(LayoutRect::new(0.0, 10.0, 64.0, 32.0))
    );
    assert_eq!(
        SharedLayoutRegistry::record("cap-card-0002", refreshed_2),
        Some(LayoutRect::new(2.0, 10.0, 64.0, 32.0))
    );
    assert_eq!(
        SharedLayoutRegistry::last("cap-card-0001"),
        Some(LayoutRect::new(1.0, 10.0, 64.0, 32.0))
    );
    assert!(SharedLayoutRegistry::remove("cap-card-0003"));
    assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES - 1);

    // First new insert fills the slot freed by removing 0003 without evicting 0001.
    let extra_0 = LayoutRect::new(9000.0, 20.0, 48.0, 48.0);
    assert_eq!(SharedLayoutRegistry::record("cap-extra-0", extra_0), None);
    assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);
    assert_eq!(
        SharedLayoutRegistry::last("cap-card-0001"),
        Some(LayoutRect::new(1.0, 10.0, 64.0, 32.0))
    );

    // Next two inserts at full capacity must evict 0001 and 0004 (skipping refreshed 0000 & 0002).
    let extra_1 = LayoutRect::new(9001.0, 20.0, 48.0, 48.0);
    let extra_2 = LayoutRect::new(9002.0, 20.0, 48.0, 48.0);
    assert_eq!(SharedLayoutRegistry::record("cap-extra-1", extra_1), None);
    assert_eq!(SharedLayoutRegistry::record("cap-extra-2", extra_2), None);

    assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);
    assert_eq!(
        SharedLayoutRegistry::last("cap-card-0000"),
        Some(refreshed_0)
    );
    assert_eq!(SharedLayoutRegistry::last("cap-card-0001"), None);
    assert_eq!(
        SharedLayoutRegistry::last("cap-card-0002"),
        Some(refreshed_2)
    );
    assert_eq!(SharedLayoutRegistry::last("cap-card-0003"), None);
    assert_eq!(SharedLayoutRegistry::last("cap-card-0004"), None);
    assert_eq!(
        SharedLayoutRegistry::last("cap-card-0005"),
        Some(LayoutRect::new(5.0, 10.0, 64.0, 32.0))
    );
    assert_eq!(SharedLayoutRegistry::last("cap-extra-0"), Some(extra_0));
    assert_eq!(SharedLayoutRegistry::last("cap-extra-1"), Some(extra_1));
    assert_eq!(SharedLayoutRegistry::last("cap-extra-2"), Some(extra_2));

    let ((hit, miss, rejected), lookup_allocs) = allocs_during(|| {
        let hit = SharedLayoutRegistry::last(black_box("cap-card-0005"));
        let miss = SharedLayoutRegistry::last(black_box("cap-card-0004"));
        let rejected = SharedLayoutRegistry::record(
            black_box("cap-nan"),
            black_box(LayoutRect::new(f32::NAN, 0.0, 10.0, 10.0)),
        );
        (hit, miss, rejected)
    });
    assert_eq!(hit, Some(LayoutRect::new(5.0, 10.0, 64.0, 32.0)));
    assert_eq!(miss, None);
    assert_eq!(rejected, None);
    assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);
    assert_eq!(
        lookup_allocs, 0,
        "SharedLayoutRegistry::last / NaN guard allocated {lookup_allocs}x"
    );
}

#[test]
fn steady_state_120hz_and_240hz_tick_and_settled_idle_zero_alloc() {
    static KEYFRAME_TRACK: [MotionPose; 65] = {
        let mut arr = [MotionPose::IDENTITY; 65];
        let mut i = 0;
        while i < 65 {
            let t = i as f32 / 64.0;
            arr[i].x = t * 96.0;
            // Non-linear parabolic arc peaking at y = -40.0 at t = 0.5 and returning to 0.0 at t = 1.0,
            // distinguishing keyframe track sampling from endpoint-to-endpoint linear tweening.
            arr[i].y = -40.0 * 4.0 * t * (1.0 - t);
            arr[i].opacity = t;
            i += 1;
        }
        arr
    };

    let _g = GlobalMotionGuard::lock();

    let spring_cfg = MotionConfig {
        initial: MotionPose {
            x: -32.0,
            y: 16.0,
            scale_x: 0.9,
            scale_y: 0.9,
            rotate: -8.0,
            opacity: 0.0,
            width: Some(48.0),
            height: Some(36.0),
        },
        animate: MotionPose {
            x: 120.0,
            y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate: 0.0,
            opacity: 1.0,
            width: Some(224.0),
            height: Some(72.0),
        },
        exit: Some(MotionPose {
            opacity: 0.0,
            width: Some(0.0),
            height: Some(0.0),
            ..MotionPose::IDENTITY
        }),
        while_hover: Some(MotionPose {
            x: 124.0,
            scale_x: 1.04,
            scale_y: 1.04,
            width: Some(228.0),
            height: Some(72.0),
            ..MotionPose::IDENTITY
        }),
        while_tap: Some(MotionPose {
            x: 120.0,
            scale_x: 0.97,
            scale_y: 0.97,
            width: Some(220.0),
            height: Some(72.0),
            ..MotionPose::IDENTITY
        }),
        driver: TransitionDriver::Spring(SpringParams::SNAPPY),
        unmount_on_exit: true,
        layout: true,
        ..MotionConfig::default()
    };

    let tween_cfg = MotionConfig {
        initial: MotionPose::transform(0.0, 20.0, 0.92),
        animate: MotionPose::transform(80.0, 0.0, 1.0),
        driver: TransitionDriver::Tween {
            duration: 0.3,
            curve: &LINEAR_CURVE,
        },
        ..MotionConfig::default()
    };

    let keyframe_cfg = MotionConfig {
        initial: KEYFRAME_TRACK[0],
        animate: KEYFRAME_TRACK[64],
        driver: TransitionDriver::Tween {
            duration: 0.25,
            curve: &LINEAR_CURVE,
        },
        keyframes: Some(&KEYFRAME_TRACK),
        ..MotionConfig::default()
    };

    for dt in [1.0_f32 / 120.0, 1.0_f32 / 240.0] {
        let mut spring_ctrl = MotionController::new(spring_cfg, true);
        let mut tween_ctrl = MotionController::new(tween_cfg, true);
        let mut kf_ctrl = MotionController::new(keyframe_cfg, true);

        let rect_a = LayoutRect::new(16.0, 24.0, 180.0, 48.0);
        let rect_b = LayoutRect::new(96.0, 40.0, 224.0, 48.0);
        assert!(!spring_ctrl.observe_layout(spring_cfg, rect_a));

        let ((active_settled, kf_min_y), active_allocs) = allocs_during(|| {
            assert!(spring_ctrl.observe_layout(black_box(spring_cfg), black_box(rect_b)));
            let mut min_y = 0.0_f32;

            for step in 0..480 {
                if step == 12 {
                    assert!(spring_ctrl.set_hovered(black_box(spring_cfg), true));
                } else if step == 20 {
                    assert!(spring_ctrl.set_pressed(black_box(spring_cfg), true));
                } else if step == 28 {
                    assert!(spring_ctrl.clear_pointer(black_box(spring_cfg)));
                }
                let s_run = spring_ctrl.tick(black_box(spring_cfg), black_box(dt));
                let t_run = tween_ctrl.tick(black_box(tween_cfg), black_box(dt));
                let k_run = kf_ctrl.tick(black_box(keyframe_cfg), black_box(dt));
                min_y = min_y.min(kf_ctrl.current_pose().y);
                if !s_run && !t_run && !k_run {
                    return (true, min_y);
                }
            }
            (false, min_y)
        });

        assert!(
            active_settled,
            "controllers failed to settle within 480 frames at dt={dt}"
        );
        assert!(
            kf_min_y <= -39.0,
            "keyframe track parabolic mid-flight arc was not sampled (min_y={kf_min_y})"
        );
        assert_eq!(
            active_allocs, 0,
            "active 120Hz/240Hz tick + retarget + FLIP loop allocated {active_allocs}x at dt={dt}"
        );
        assert!(!spring_ctrl.is_animating());
        assert!(spring_ctrl.current_pose().approx_eq(spring_cfg.animate));
        assert!(spring_ctrl.layout_delta().is_identity());
        assert_eq!(spring_ctrl.velocity(), MotionVelocity::ZERO);
        assert!(tween_ctrl.current_pose().approx_eq(tween_cfg.animate));
        assert!(kf_ctrl.current_pose().approx_eq(KEYFRAME_TRACK[64]));

        let (any_idle_dirty, idle_allocs) = allocs_during(|| {
            let mut dirty = false;
            for _ in 0..500 {
                dirty |= spring_ctrl.observe_layout(black_box(spring_cfg), black_box(rect_b));
                dirty |= spring_ctrl.tick(black_box(spring_cfg), black_box(dt));
                dirty |= tween_ctrl.tick(black_box(tween_cfg), black_box(dt));
                dirty |= kf_ctrl.tick(black_box(keyframe_cfg), black_box(dt));
            }
            dirty
        });

        assert!(
            !any_idle_dirty,
            "settled controllers must never request redraws during idle checks at dt={dt}"
        );
        assert_eq!(
            idle_allocs, 0,
            "settled idle 120Hz/240Hz checks allocated {idle_allocs}x at dt={dt}"
        );
    }
}

#[test]
fn shared_layout_existing_key_update_and_reduced_motion_zero_alloc() {
    let _g = GlobalMotionGuard::lock();

    let id = "steady-dragged-shared-pill";
    let seed = LayoutRect::new(0.0, 12.0, 96.0, 32.0);
    assert_eq!(SharedLayoutRegistry::record(id, seed), None);

    let (last_seen, shared_allocs) = allocs_during(|| {
        let mut prev = None;
        for frame in 1..=240 {
            let next = LayoutRect::new(frame as f32 * 1.5, 12.0, 96.0, 32.0);
            prev = SharedLayoutRegistry::record(black_box(id), black_box(next));
            let _ = black_box(SharedLayoutRegistry::last(black_box(id)));
        }
        prev
    });

    assert_eq!(
        last_seen,
        Some(LayoutRect::new(239.0 * 1.5, 12.0, 96.0, 32.0))
    );
    assert_eq!(
        shared_allocs, 0,
        "updating existing SharedLayoutRegistry entry at 240Hz allocated {shared_allocs}x"
    );

    let cfg = MotionConfig {
        initial: MotionPose::transform(-40.0, 0.0, 0.85),
        animate: MotionPose::transform(0.0, 0.0, 1.0),
        exit: Some(MotionPose::transform(40.0, 0.0, 0.85)),
        while_hover: Some(MotionPose::transform(0.0, -2.0, 1.03)),
        driver: TransitionDriver::Spring(SpringParams::BOUNCY),
        unmount_on_exit: true,
        layout: true,
        ..MotionConfig::default()
    };

    set_reduced_motion(true);
    let r_a = LayoutRect::new(0.0, 0.0, 120.0, 36.0);
    let r_b = LayoutRect::new(80.0, 16.0, 160.0, 36.0);
    let ((hovered_pose, final_pose, final_phase, mounted, any_tick), reduced_allocs) =
        allocs_during(|| {
            let mut ctrl = MotionController::new(black_box(cfg), true);
            let mut running = ctrl.tick(black_box(cfg), black_box(1.0 / 120.0));
            running |= ctrl.observe_layout(black_box(cfg), black_box(r_a));
            running |= ctrl.observe_layout(black_box(cfg), black_box(r_b));
            assert!(ctrl.set_hovered(black_box(cfg), true));
            let hovered_pose = ctrl.current_pose();
            running |= ctrl.tick(black_box(cfg), black_box(1.0 / 120.0));
            assert!(ctrl.set_active_when(black_box(cfg), false));
            running |= ctrl.tick(black_box(cfg), black_box(1.0 / 120.0));
            (
                hovered_pose,
                ctrl.current_pose(),
                ctrl.phase(),
                ctrl.is_mounted(cfg),
                running,
            )
        });

    assert!(hovered_pose.approx_eq(cfg.while_hover.unwrap()));
    assert!(final_pose.approx_eq(cfg.exit.unwrap()));
    assert_eq!(final_phase, MotionPhase::Exited);
    assert!(!mounted);
    assert!(
        !any_tick,
        "reduced-motion ticks/FLIP must never schedule frames"
    );
    assert_eq!(
        reduced_allocs, 0,
        "reduced-motion lifecycle & ticks allocated {reduced_allocs}x"
    );
}
