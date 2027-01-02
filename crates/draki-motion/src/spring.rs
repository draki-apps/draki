//! Exact analytical damped harmonic spring and exponential inertia decay solvers.
//!
//! Solving the ODE `m * x'' + c * x' + k * (x - target) = 0` in closed form guarantees:
//! - Unconditional numerical stability for any frame delta `dt` (no step explosion on frame hitch).
//! - Exact continuous velocity preservation across mid-flight target interruptions.
//! - O(1) cost per channel per frame.

use std::f32::consts::TAU;

use crate::pose::{MIN_SCALE, MotionPose, MotionVelocity};

/// Maximum single-step delta (seconds) to avoid extreme jumps after system sleep/suspend.
const MAX_STEP_DT: f32 = 0.25;

/// Settling tolerances for a single animated channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelTolerance {
    pub pos_eps: f32,
    pub vel_eps: f32,
}

impl ChannelTolerance {
    pub const fn new(pos_eps: f32, vel_eps: f32) -> Self {
        Self { pos_eps, vel_eps }
    }
}

/// Physical parameters for a damped harmonic spring (`m * x'' + c * x' + k * x = 0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    /// Settling threshold for pixel/degree channels (`x`, `y`, `rotate`, `width`, `height`).
    pub rest_delta: f32,
    /// Settling threshold for channel velocities (units/sec).
    pub rest_speed: f32,
}

impl Default for SpringParams {
    fn default() -> Self {
        Self::SNAPPY
    }
}

impl SpringParams {
    /// Crisp, critically-damped spring tuned for macOS/iOS 26 sidebars & panels (no jitter).
    pub const SIDEBAR: Self = Self::new(380.0, 36.0, 1.0);
    /// Responsive spring for interactive controls (buttons, pills, hover/tap).
    pub const SNAPPY: Self = Self::new(420.0, 32.0, 1.0);
    /// Smooth modal/sheet entrance spring with minimal overshoot.
    pub const SMOOTH: Self = Self::new(300.0, 30.0, 1.0);
    /// Expressive bouncy spring for playful micro-interactions.
    pub const BOUNCY: Self = Self::new(320.0, 18.0, 1.0);

    pub const fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
            rest_delta: 0.08,
            rest_speed: 0.4,
        }
    }

    /// Advances a single scalar channel from `(pos, vel)` toward `target` over `dt` seconds,
    /// returning `(next_pos, next_vel, settled)`.
    #[inline]
    pub fn step_scalar(
        self,
        pos: f32,
        target: f32,
        vel: f32,
        dt: f32,
        tol: ChannelTolerance,
    ) -> (f32, f32, bool) {
        PoseStepper::new(self, sanitize_step_dt(dt)).step(pos, target, vel, sanitize_tol(tol))
    }

    /// Evaluates the closed-form pose at absolute `elapsed` seconds starting from `from` with
    /// initial velocity `0` (used for deterministic DevTools scrub previews).
    pub fn evaluate_pose_at(
        self,
        from: MotionPose,
        to: MotionPose,
        elapsed: f32,
    ) -> (MotionPose, bool) {
        // Non-finite scrub times must not enter the stepper. `+Inf` is the settled end
        // pose; NaN / -Inf match a zero-elapsed sample.
        if !elapsed.is_finite() {
            return if elapsed.is_infinite() && elapsed.is_sign_positive() {
                (to, true)
            } else {
                (from, from.approx_eq(to))
            };
        }
        if elapsed <= 0.0 {
            return (from, from.approx_eq(to));
        }
        let (pose, _, settled) =
            self.advance_pose_unclamped(from, to, MotionVelocity::ZERO, elapsed);
        (pose, settled)
    }

    /// Advances all channels of `current` toward `target`, preserving per-channel velocities.
    /// Returns `(next_pose, next_velocity, all_settled)`.
    #[inline]
    pub fn step_pose(
        self,
        current: MotionPose,
        target: MotionPose,
        vel: MotionVelocity,
        dt: f32,
    ) -> (MotionPose, MotionVelocity, bool) {
        self.advance_pose_unclamped(current, target, vel, sanitize_step_dt(dt))
    }

    #[inline]
    fn advance_pose_unclamped(
        self,
        current: MotionPose,
        target: MotionPose,
        vel: MotionVelocity,
        dt: f32,
    ) -> (MotionPose, MotionVelocity, bool) {
        let rest_delta = if self.rest_delta.is_finite() {
            self.rest_delta.max(1e-5)
        } else {
            0.08
        };
        let rest_speed = if self.rest_speed.is_finite() {
            self.rest_speed.max(1e-4)
        } else {
            0.4
        };
        let px_tol = ChannelTolerance::new(rest_delta, rest_speed);
        let unit_tol = ChannelTolerance::new(
            (rest_delta * 0.005).clamp(1e-6, 0.001),
            (rest_speed * 0.01).clamp(1e-5, 0.01),
        );
        let mut stepper = PoseStepper::new(self, dt);

        let (x, vx, sx) = stepper.step(current.x, target.x, vel.x, px_tol);
        let (y, vy, sy) = stepper.step(current.y, target.y, vel.y, px_tol);

        let target_sx = if target.scale_x.is_finite() {
            target.scale_x.max(MIN_SCALE)
        } else {
            MIN_SCALE
        };
        let (scale_x, vsx, ssx) = clamp_bounded_step(
            stepper.step(current.scale_x, target_sx, vel.scale_x, unit_tol),
            target_sx,
            unit_tol,
            MIN_SCALE,
            f32::INFINITY,
        );
        let target_sy = if target.scale_y.is_finite() {
            target.scale_y.max(MIN_SCALE)
        } else {
            MIN_SCALE
        };
        let (scale_y, vsy, ssy) = clamp_bounded_step(
            stepper.step(current.scale_y, target_sy, vel.scale_y, unit_tol),
            target_sy,
            unit_tol,
            MIN_SCALE,
            f32::INFINITY,
        );
        let (rotate, vr, sr) = stepper.step(current.rotate, target.rotate, vel.rotate, px_tol);

        let target_op = if target.opacity.is_finite() {
            target.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (opacity, vop, sop) = clamp_bounded_step(
            stepper.step(current.opacity, target_op, vel.opacity, unit_tol),
            target_op,
            unit_tol,
            0.0,
            1.0,
        );

        let (width, vw, sw) = match (current.width, target.width) {
            (Some(cw), Some(tw)) => {
                let target_w = if tw.is_finite() { tw.max(0.0) } else { 0.0 };
                let (nw, nvw, done) = clamp_bounded_step(
                    stepper.step(cw, target_w, vel.width, px_tol),
                    target_w,
                    px_tol,
                    0.0,
                    f32::INFINITY,
                );
                (Some(nw), nvw, done)
            }
            (_, t_opt) => (
                t_opt.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }),
                0.0,
                true,
            ),
        };

        let (height, vh, sh) = match (current.height, target.height) {
            (Some(ch), Some(th)) => {
                let target_h = if th.is_finite() { th.max(0.0) } else { 0.0 };
                let (nh, nvh, done) = clamp_bounded_step(
                    stepper.step(ch, target_h, vel.height, px_tol),
                    target_h,
                    px_tol,
                    0.0,
                    f32::INFINITY,
                );
                (Some(nh), nvh, done)
            }
            (_, t_opt) => (
                t_opt.map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }),
                0.0,
                true,
            ),
        };

        let next_pose = MotionPose {
            x,
            y,
            scale_x,
            scale_y,
            rotate,
            opacity,
            width,
            height,
        };
        let next_vel = MotionVelocity {
            x: vx,
            y: vy,
            scale_x: vsx,
            scale_y: vsy,
            rotate: vr,
            opacity: vop,
            width: vw,
            height: vh,
        };
        let settled = sx && sy && ssx && ssy && sr && sop && sw && sh;
        (next_pose, next_vel, settled)
    }
}

/// Converts perceptual Apple/SwiftUI spring parameters (`bounce` in `-1.0..=1.0`,
/// `visual_duration` in seconds) into exact physical [`SpringParams`].
///
/// - `bounce == 0.0`: critically damped (no overshoot, silky stop)
/// - `bounce > 0.0`: underdamped (playful overshoot)
/// - `bounce < 0.0`: overdamped (extra smooth/heavy)
pub fn spring_from_bounce(bounce: f32, visual_duration: f32) -> SpringParams {
    if !bounce.is_finite() || !visual_duration.is_finite() {
        return SpringParams::SNAPPY;
    }
    let duration = visual_duration.clamp(0.05, 5.0);
    let bounce = bounce.clamp(-0.95, 0.95);
    let mass = 1.0_f32;
    let stiffness = (TAU / duration).powi(2) * mass;
    // `bounce` is clamped above -1, so `1 + bounce` stays >= 0.05.
    let damping_ratio = if bounce >= 0.0 {
        1.0 - bounce
    } else {
        1.0 / (1.0 + bounce)
    };
    let damping = 2.0 * damping_ratio * (stiffness * mass).sqrt();
    if !stiffness.is_finite() || !damping.is_finite() || damping_ratio <= 0.0 {
        return SpringParams::SNAPPY;
    }
    SpringParams::new(stiffness, damping, mass)
}

/// Exponential inertial decay parameters for gesture momentum coasting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecayParams {
    /// Time constant in seconds (higher = glides further). Typical value: `0.325`.
    pub time_constant: f32,
    /// Speed threshold below which motion snaps to rest.
    pub rest_speed: f32,
}

impl Default for DecayParams {
    fn default() -> Self {
        Self {
            time_constant: 0.325,
            rest_speed: 1.0,
        }
    }
}

impl DecayParams {
    /// Advances a scalar value under pure exponential friction (`v(t) = v0 * e^(-t / tau)`).
    pub fn step_scalar(self, pos: f32, vel: f32, dt: f32) -> (f32, f32, bool) {
        if !pos.is_finite()
            || !vel.is_finite()
            || !self.time_constant.is_finite()
            || !self.rest_speed.is_finite()
        {
            let safe_pos = if pos.is_finite() { pos } else { 0.0 };
            return (safe_pos, 0.0, true);
        }
        let dt = sanitize_step_dt(dt);
        let tau = self.time_constant.max(1e-3);
        let rest_speed = self.rest_speed.max(1e-4);
        if vel.abs() <= rest_speed {
            return (pos, 0.0, true);
        }
        if dt <= 0.0 {
            return (pos, vel, false);
        }
        let decay = (-(dt as f64) / (tau as f64)).exp();
        let next_pos = pos as f64 + vel as f64 * tau as f64 * (1.0 - decay);
        let next_vel = vel as f64 * decay;
        let (Some(next_pos), Some(next_vel)) = (finite_f32(next_pos), finite_f32(next_vel)) else {
            return (pos, 0.0, true);
        };
        if next_vel.abs() <= rest_speed
            || (next_pos.to_bits() == pos.to_bits() && next_vel.to_bits() == vel.to_bits())
        {
            (next_pos, 0.0, true)
        } else {
            (next_pos, next_vel, false)
        }
    }

    /// Computes the exact resting target position for initial `(pos, vel)`.
    pub fn projected_target(self, pos: f32, vel: f32) -> f32 {
        if !pos.is_finite() || !vel.is_finite() || !self.time_constant.is_finite() {
            return if pos.is_finite() { pos } else { 0.0 };
        }
        let tau = self.time_constant.max(1e-3) as f64;
        finite_f32(pos as f64 + vel as f64 * tau).unwrap_or(pos)
    }
}

#[inline]
pub(crate) fn sanitize_step_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0.0, MAX_STEP_DT)
    } else if dt.is_infinite() && dt.is_sign_positive() {
        MAX_STEP_DT
    } else {
        0.0
    }
}

#[inline]
fn finite_f32(v: f64) -> Option<f32> {
    if v.is_finite() && v.abs() <= f64::from(f32::MAX) {
        Some(v as f32)
    } else {
        None
    }
}

#[inline(always)]
fn sanitize_tol(tol: ChannelTolerance) -> ChannelTolerance {
    ChannelTolerance {
        pos_eps: if tol.pos_eps.is_finite() {
            tol.pos_eps.max(1e-6)
        } else {
            0.08
        },
        vel_eps: if tol.vel_eps.is_finite() {
            tol.vel_eps.max(1e-5)
        } else {
            0.4
        },
    }
}

#[inline(always)]
pub(crate) fn clamp_bounded_step(
    (pos, vel, settled): (f32, f32, bool),
    target: f32,
    tol: ChannelTolerance,
    min_bound: f32,
    max_bound: f32,
) -> (f32, f32, bool) {
    if settled && pos >= min_bound && pos <= max_bound {
        return (pos, 0.0, true);
    }
    if !settled && pos > min_bound && pos < max_bound {
        return (pos, vel, false);
    }
    let bounded_pos = pos.clamp(min_bound, max_bound);
    if settled {
        return (bounded_pos, 0.0, true);
    }
    let bounded_vel = if pos <= min_bound {
        vel.max(0.0)
    } else {
        vel.min(0.0)
    };
    let pos_eps = tol.pos_eps.max(target.abs() * (4.0 * f32::EPSILON));
    if (bounded_pos - target).abs() <= pos_eps && bounded_vel.abs() <= tol.vel_eps {
        (target, 0.0, true)
    } else {
        (bounded_pos, bounded_vel, false)
    }
}

pub(crate) struct PoseStepper {
    params: SpringParams,
    dt: f32,
    params_valid: bool,
    kernel: Option<SpringKernel>,
}

impl PoseStepper {
    #[inline(always)]
    pub(crate) fn new(params: SpringParams, dt: f32) -> Self {
        let params_valid = params.stiffness.is_finite()
            && params.damping.is_finite()
            && params.mass.is_finite()
            && params.stiffness > 0.0
            && params.damping > 0.0
            && params.mass > 0.0;
        Self {
            params,
            dt,
            params_valid,
            kernel: None,
        }
    }

    /// Steps a single channel assuming `tol.pos_eps >= 1e-6` and `tol.vel_eps >= 1e-5` are finite.
    #[inline(always)]
    pub(crate) fn step(
        &mut self,
        pos: f32,
        target: f32,
        vel: f32,
        tol: ChannelTolerance,
    ) -> (f32, f32, bool) {
        if !self.params_valid || !pos.is_finite() || !target.is_finite() || !vel.is_finite() {
            let safe_target = if target.is_finite() { target } else { 0.0 };
            return (safe_target, 0.0, true);
        }
        let pos_eps = f64::from(tol.pos_eps.max(target.abs() * (4.0 * f32::EPSILON)));
        let x0 = f64::from(pos) - f64::from(target);
        if x0.abs() <= pos_eps && f64::from(vel).abs() <= f64::from(tol.vel_eps) {
            return (target, 0.0, true);
        }
        if self.dt <= 0.0 {
            return (pos, vel, false);
        }

        // Integrate in f64 so large `k * m` / zeta or extreme `pos - target` never overflow f32 or cancel.
        let params = self.params;
        let dt = self.dt;
        let kernel = *self.kernel.get_or_insert_with(|| {
            SpringKernel::new(
                params.stiffness as f64,
                params.damping as f64,
                params.mass as f64,
                dt as f64,
            )
        });
        let (x, v) = kernel.eval(x0, f64::from(vel));
        let Some(next_pos) = finite_f32(f64::from(target) + x) else {
            return (target, 0.0, true);
        };
        let Some(v) = finite_f32(v) else {
            return (target, 0.0, true);
        };

        if (x.abs() <= pos_eps && v.abs() <= tol.vel_eps)
            || (next_pos.to_bits() == pos.to_bits() && v.to_bits() == vel.to_bits())
        {
            (target, 0.0, true)
        } else {
            (next_pos, v, false)
        }
    }
}

/// Precomputed closed-form damped harmonic step basis in `f64` for a fixed `(k, c, m, dt)`.
///
/// Overdamped roots use the stable pair `r2 = -w0 * (zeta + sqrt(zeta^2 - 1))`,
/// `r1 = w0^2 / r2` so `zeta > 4096` does not cancel to `0` in `f32`.
#[derive(Clone, Copy)]
enum SpringKernel {
    Zero,
    Critical {
        w0: f64,
        dt: f64,
        exp: f64,
    },
    Underdamped {
        w0: f64,
        zeta: f64,
        wd: f64,
        exp: f64,
        sin: f64,
        cos: f64,
    },
    Overdamped {
        r1: f64,
        r2: f64,
        denom: f64,
        e1: f64,
        e2: f64,
    },
}

impl SpringKernel {
    fn new(stiffness: f64, damping: f64, mass: f64, dt: f64) -> Self {
        let k = stiffness.max(1e-3);
        let c = damping.max(1e-3);
        let m = mass.max(1e-3);
        let w0 = (k / m).sqrt();
        let zeta = c / (2.0 * (k * m).sqrt());
        if !w0.is_finite() || !zeta.is_finite() {
            return Self::Zero;
        }

        if (zeta - 1.0).abs() < 1e-4 {
            let exp = (-w0 * dt).exp();
            if exp == 0.0 {
                return Self::Zero;
            }
            Self::Critical { w0, dt, exp }
        } else if zeta < 1.0 {
            let wd = w0 * (1.0 - zeta * zeta).max(0.0).sqrt();
            if wd < 1e-8 {
                let exp = (-w0 * dt).exp();
                if exp == 0.0 {
                    return Self::Zero;
                }
                return Self::Critical { w0, dt, exp };
            }
            let exp = (-zeta * w0 * dt).exp();
            if exp == 0.0 {
                return Self::Zero;
            }
            let (sin, cos) = (wd * dt).sin_cos();
            Self::Underdamped {
                w0,
                zeta,
                wd,
                exp,
                sin,
                cos,
            }
        } else {
            let disc = (zeta * zeta - 1.0).max(0.0).sqrt();
            let r2 = -w0 * (zeta + disc);
            if !r2.is_finite() || r2.abs() < 1e-12 {
                return Self::Zero;
            }
            let r1 = (w0 * w0) / r2;
            let denom = r1 - r2;
            if !r1.is_finite() || !denom.is_finite() {
                return Self::Zero;
            }
            if denom.abs() < 1e-12 {
                let exp = (-w0 * dt).exp();
                return if exp == 0.0 {
                    Self::Zero
                } else {
                    Self::Critical { w0, dt, exp }
                };
            }
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            Self::Overdamped {
                r1,
                r2,
                denom,
                e1,
                e2,
            }
        }
    }

    #[inline]
    fn eval(self, x0: f64, vel: f64) -> (f64, f64) {
        match self {
            Self::Zero => (0.0, 0.0),
            Self::Critical { w0, dt, exp } => {
                let a = x0;
                let b = vel + w0 * x0;
                let x = exp * (a + b * dt);
                let v = exp * (b - w0 * (a + b * dt));
                (x, v)
            }
            Self::Underdamped {
                w0,
                zeta,
                wd,
                exp,
                sin,
                cos,
            } => {
                let a = x0;
                let b = (vel + zeta * w0 * x0) / wd;
                let x = exp * (a * cos + b * sin);
                let v = exp * ((-zeta * w0 * a + wd * b) * cos + (-zeta * w0 * b - wd * a) * sin);
                (x, v)
            }
            Self::Overdamped {
                r1,
                r2,
                denom,
                e1,
                e2,
            } => {
                let c1 = (vel - r2 * x0) / denom;
                let c2 = (r1 * x0 - vel) / denom;
                let x = c1 * e1 + c2 * e2;
                let v = c1 * r1 * e1 + c2 * r2 * e2;
                (x, v)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underdamped_spring_overshoots_and_settles() {
        let spring = SpringParams::new(260.0, 12.0, 1.0);
        let mut pos = 0.0;
        let mut vel = 0.0;
        let mut max_pos = 0.0_f32;
        let mut settled = false;
        let tol = ChannelTolerance::new(0.05, 0.2);
        for _ in 0..300 {
            let (np, nv, done) = spring.step_scalar(pos, 100.0, vel, 1.0 / 60.0, tol);
            pos = np;
            vel = nv;
            max_pos = max_pos.max(pos);
            if done {
                settled = true;
                break;
            }
        }
        assert!(
            max_pos > 105.0,
            "expected underdamped overshoot, got max={max_pos}"
        );
        assert!(settled);
        assert_eq!(pos, 100.0);
    }

    #[test]
    fn critically_damped_spring_reaches_target_without_overshoot() {
        let spring = spring_from_bounce(0.0, 0.35);
        let mut pos = 48.0;
        let mut vel = 0.0;
        let mut settled = false;
        let tol = ChannelTolerance::new(0.05, 0.2);
        for _ in 0..240 {
            let (np, nv, done) = spring.step_scalar(pos, 224.0, vel, 1.0 / 120.0, tol);
            assert!(
                np <= 224.05,
                "critically damped sidebar spring must not overshoot: {np}"
            );
            pos = np;
            vel = nv;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(pos, 224.0);
    }

    #[test]
    fn mid_flight_retarget_preserves_momentum_smoothly() {
        let spring = SpringParams::SIDEBAR;
        let mut pose = MotionPose {
            width: Some(48.0),
            ..MotionPose::IDENTITY
        };
        let open = MotionPose {
            width: Some(224.0),
            ..MotionPose::IDENTITY
        };
        let closed = pose;
        let mut vel = MotionVelocity::ZERO;

        // Advance 6 frames toward open -> positive outward velocity.
        for _ in 0..6 {
            let (np, nv, _) = spring.step_pose(pose, open, vel, 1.0 / 60.0);
            pose = np;
            vel = nv;
        }
        let mid_w = pose.width.unwrap();
        assert!(mid_w > 60.0 && mid_w < 200.0);
        assert!(
            vel.width > 100.0,
            "expected positive opening velocity, got {}",
            vel.width
        );

        // Retarget immediately back to closed: on the very first 1ms step, inertia carries
        // slightly forward before smoothly turning around (proving velocity preservation!).
        let (first_back, vel_after, _) = spring.step_pose(pose, closed, vel, 0.004);
        assert!(
            first_back.width.unwrap() > mid_w,
            "momentum must carry through turn-around instead of snapping velocity to 0"
        );
        assert!(
            vel_after.width < vel.width,
            "spring force must decelerate immediately"
        );

        // Continues cleanly to closed target.
        let mut p = first_back;
        let mut v = vel_after;
        let mut settled = false;
        for _ in 0..240 {
            let (np, nv, done) = spring.step_pose(p, closed, v, 1.0 / 60.0);
            p = np;
            v = nv;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(p.width, Some(48.0));
    }

    #[test]
    fn overdamped_spring_and_decay_are_stable_even_on_huge_dt() {
        let over = spring_from_bounce(-0.5, 0.4);
        let tol = ChannelTolerance::new(0.05, 0.2);

        // Non-positive dt makes zero progress and remains unsettled.
        assert_eq!(
            over.step_scalar(0.0, 200.0, 0.0, 0.0, tol),
            (0.0, 0.0, false)
        );
        assert_eq!(
            over.step_scalar(0.0, 200.0, 0.0, -0.5, tol),
            (0.0, 0.0, false)
        );

        // Huge dt clamps to MAX_STEP_DT and advances monotonically toward target without overshoot.
        let (p_clamped, v_clamped, _) = over.step_scalar(0.0, 200.0, 0.0, 10.0, tol);
        let (p_max, v_max, _) = over.step_scalar(0.0, 200.0, 0.0, MAX_STEP_DT, tol);
        assert!((p_clamped - p_max).abs() < 1e-5 && (v_clamped - v_max).abs() < 1e-5);
        assert!(p_clamped > 10.0 && p_clamped <= 200.0 && v_clamped > 0.0);

        // Stepping overdamped spring converges monotonically without overshoot.
        let mut pos = 0.0;
        let mut vel = 0.0;
        let mut settled = false;
        for _ in 0..400 {
            let (np, nv, done) = over.step_scalar(pos, 200.0, vel, 1.0 / 60.0, tol);
            assert!(
                np >= pos - 1e-4 && np <= 200.0 + 1e-4,
                "non-monotonic overdamped step: {pos} -> {np}"
            );
            pos = np;
            vel = nv;
            if done {
                settled = true;
                break;
            }
        }
        assert!(settled && pos == 200.0);

        // Decay matches exact closed-form exponential friction and clamps huge dt.
        let decay = DecayParams::default();
        let dt = 0.1_f32;
        let expected_decay = (-dt / decay.time_constant).exp();
        let (dp, dv, done) = decay.step_scalar(10.0, 400.0, dt);
        assert!(!done);
        assert!((dv - 400.0 * expected_decay).abs() < 1e-3);
        assert!((dp - (10.0 + 400.0 * decay.time_constant * (1.0 - expected_decay))).abs() < 1e-3);

        let (hp, hv, _) = decay.step_scalar(10.0, 400.0, 10.0);
        let (mp, mv, _) = decay.step_scalar(10.0, 400.0, MAX_STEP_DT);
        assert!((hp - mp).abs() < 1e-5 && (hv - mv).abs() < 1e-5);

        let projected = decay.projected_target(10.0, 400.0);
        let (mut dpos, mut dvel, mut dsettled) = (10.0, 400.0, false);
        for _ in 0..300 {
            let (np, nv, done) = decay.step_scalar(dpos, dvel, 1.0 / 60.0);
            dpos = np;
            dvel = nv;
            if done {
                dsettled = true;
                break;
            }
        }
        assert!(dsettled && dvel == 0.0);
        assert!((dpos - projected).abs() <= decay.rest_speed * decay.time_constant + 0.5);
    }

    #[test]
    fn evaluate_pose_at_handles_zero_elapsed_and_multi_chunk_scrub() {
        let spring = SpringParams::SIDEBAR;
        let from = MotionPose {
            width: Some(48.0),
            opacity: 0.0,
            ..MotionPose::IDENTITY
        };
        let to = MotionPose {
            width: Some(224.0),
            opacity: 1.0,
            ..MotionPose::IDENTITY
        };

        let (p0, done0) = spring.evaluate_pose_at(from, to, 0.0);
        assert!(!done0 && p0.approx_eq(from));
        let (_, same_done) = spring.evaluate_pose_at(to, to, 0.0);
        assert!(same_done);

        let (p_mid, done_mid) = spring.evaluate_pose_at(from, to, 0.08);
        assert!(!done_mid && p_mid.width.unwrap() > 60.0 && p_mid.width.unwrap() < 220.0);

        let (p_end, done_end) = spring.evaluate_pose_at(from, to, 2.0);
        assert!(done_end && p_end.approx_eq(to));
    }

    #[test]
    fn non_finite_inputs_do_not_poison_spring_decay_or_scrub() {
        let spring = SpringParams::SNAPPY;
        let tol = ChannelTolerance::new(0.05, 0.2);
        let (p, v, settled) = spring.step_scalar(f32::NAN, 10.0, 3.0, 0.016, tol);
        assert!(settled && p == 10.0 && v == 0.0);
        let (p, v, settled) = spring.step_scalar(1.0, f32::INFINITY, 0.0, 0.016, tol);
        assert!(settled && p == 0.0 && v == 0.0);
        let (p, v, settled) = spring.step_scalar(2.0, 10.0, f32::NAN, 0.016, tol);
        assert!(settled && p == 10.0 && v == 0.0);
        let (p, v, settled) = spring.step_scalar(2.0, 10.0, 1.0, f32::NAN, tol);
        assert!(!settled && p == 2.0 && v == 1.0);
        let poisoned = SpringParams::new(f32::NAN, 1.0, 1.0);
        let (p, v, settled) = poisoned.step_scalar(2.0, 10.0, 1.0, 0.016, tol);
        assert!(settled && p == 10.0 && v == 0.0);

        let from = MotionPose::transform(0.0, 0.0, 1.0);
        let to = MotionPose::transform(40.0, 0.0, 1.0);
        let (pose, done) = spring.evaluate_pose_at(from, to, f32::INFINITY);
        assert!(done && pose.approx_eq(to));
        let (pose, done) = spring.evaluate_pose_at(from, to, f32::NAN);
        assert!(!done && pose.approx_eq(from));
        let (pose, done) = spring.evaluate_pose_at(from, to, f32::NEG_INFINITY);
        assert!(!done && pose.approx_eq(from));
        let (pose, done) = spring.evaluate_pose_at(from, to, -4.0);
        assert!(!done && pose.approx_eq(from));
        let started = std::time::Instant::now();
        let (pose, done) = spring.evaluate_pose_at(from, to, 1.0e9);
        assert!(
            started.elapsed().as_millis() < 500,
            "scrub of 1e9 must stay bounded"
        );
        assert!(done && pose.approx_eq(to) && pose.x.is_finite());

        let bounce = spring_from_bounce(f32::NAN, f32::INFINITY);
        assert!(
            bounce.stiffness.is_finite() && bounce.damping.is_finite() && bounce.mass.is_finite()
        );

        let decay = DecayParams::default();
        let (p, v, settled) = decay.step_scalar(f32::NAN, 20.0, 0.1);
        assert!(settled && p == 0.0 && v == 0.0);
        let (p, v, settled) = decay.step_scalar(4.0, 20.0, f32::NAN);
        assert!(!settled && p == 4.0 && v == 20.0);
        assert_eq!(
            DecayParams {
                time_constant: f32::NAN,
                rest_speed: 1.0
            }
            .projected_target(3.0, 9.0),
            3.0
        );
        assert!(decay.projected_target(f32::INFINITY, 1.0).is_finite());
    }

    #[test]
    fn extreme_overdamped_zeta_and_large_mass_still_advance() {
        // zeta ~= 5000. The naive root `-w0*zeta + w0*sqrt(zeta^2-1)` collapses to 0 in f32.
        let spring = SpringParams::new(1.0, 10_000.0, 1.0);
        let tol = ChannelTolerance::new(1e-4, 1e-4);
        let (p, v, settled) = spring.step_scalar(0.0, 1.0, 0.0, MAX_STEP_DT, tol);
        assert!(!settled, "extreme damping must not look already settled");
        assert!(
            p.is_finite() && v.is_finite() && p > 0.0 && p < 1.0,
            "got pos={p} vel={v}"
        );

        // k*m = 1e40 overflows f32 but is exact in the f64 solver (critically damped).
        let heavy = SpringParams::new(1.0e20, 2.0e20, 1.0e20);
        let (p, v, settled) = heavy.step_scalar(0.0, 10.0, 0.0, 0.05, tol);
        assert!(
            !settled && p.is_finite() && v.is_finite() && p > 0.0 && p < 10.0,
            "got {p}"
        );
    }
}
