//! Easing curve sampling, analytical cubic-bezier evaluation, and keyframe track lookup.

use crate::pose::MotionPose;

/// Pre-baked linear 65-sample LUT (`0.0..=1.0`).
pub const LINEAR_CURVE: [f32; 65] = {
    let mut arr = [0.0; 65];
    let mut i = 0;
    while i < 65 {
        arr[i] = i as f32 / 64.0;
        i += 1;
    }
    arr
};

/// Linearly samples a 65-point baked easing curve LUT at normalized progress `t` in `[0, 1]`.
pub fn sample_curve(curve: &[f32; 65], t: f32) -> f32 {
    if !t.is_finite() {
        let end = t.is_infinite() && t.is_sign_positive();
        return finite_or(
            if end { curve[64] } else { curve[0] },
            if end { 1.0 } else { 0.0 },
        );
    }
    let clamped = t.clamp(0.0, 1.0);
    let scaled = clamped * 64.0;
    let idx = (scaled as usize).min(63);
    let frac = scaled - idx as f32;
    let y = curve[idx] + (curve[idx + 1] - curve[idx]) * frac;
    if y.is_finite() { y } else { clamped }
}

/// Linearly samples a 65-point baked keyframe pose track at normalized progress `t` in `[0, 1]`.
pub fn sample_track(track: &[MotionPose; 65], t: f32) -> MotionPose {
    if !t.is_finite() {
        return if t.is_infinite() && t.is_sign_positive() {
            track[64]
        } else {
            track[0]
        };
    }
    let clamped = t.clamp(0.0, 1.0);
    let scaled = clamped * 64.0;
    let idx = (scaled as usize).min(63);
    let frac = scaled - idx as f32;
    let pose = track[idx].lerp(track[idx + 1], frac);
    if pose_is_finite(pose) {
        pose
    } else if clamped >= 1.0 {
        track[64]
    } else {
        track[0]
    }
}

#[inline]
fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline]
fn pose_is_finite(pose: MotionPose) -> bool {
    pose.x.is_finite()
        && pose.y.is_finite()
        && pose.scale_x.is_finite()
        && pose.scale_y.is_finite()
        && pose.rotate.is_finite()
        && pose.opacity.is_finite()
        && pose.width.is_none_or(|w| w.is_finite())
        && pose.height.is_none_or(|h| h.is_finite())
}

#[inline]
fn cubic_at(p1: f32, p2: f32, u: f32) -> f32 {
    let inv = 1.0 - u;
    3.0 * inv * inv * u * p1 + 3.0 * inv * u * u * p2 + u * u * u
}

#[inline]
fn cubic_deriv_at(p1: f32, p2: f32, u: f32) -> f32 {
    let inv = 1.0 - u;
    3.0 * inv * inv * p1 + 6.0 * inv * u * (p2 - p1) + 3.0 * u * u * (1.0 - p2)
}

/// Evaluates standard CSS/Motion `cubic-bezier(x1, y1, x2, y2)` at progress `x` in `[0, 1]`.
pub fn evaluate_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if !x.is_finite() {
        return if x.is_infinite() && x.is_sign_positive() {
            1.0
        } else {
            0.0
        };
    }
    if !x1.is_finite() || !y1.is_finite() || !x2.is_finite() || !y2.is_finite() {
        return x.clamp(0.0, 1.0);
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if (x1 - y1).abs() < 1e-6 && (x2 - y2).abs() < 1e-6 {
        return x;
    }

    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = x;
    for _ in 0..8 {
        let err = cubic_at(x1, x2, u) - x;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let d = cubic_deriv_at(x1, x2, u);
        if d.abs() > 1e-6 {
            let next = u - err / d;
            u = if next > lo && next < hi {
                next
            } else {
                (lo + hi) * 0.5
            };
        } else {
            u = (lo + hi) * 0.5;
        }
    }
    let y = cubic_at(y1, y2, u);
    if y.is_finite() { y } else { x.clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_track_and_bezier_match_analytical_identities_and_boundaries() {
        // Non-linear quadratic LUT exercises fractional sub-sample interpolation (frac = 0.5).
        let mut quad = [0.0_f32; 65];
        for (i, slot) in quad.iter_mut().enumerate() {
            let t = i as f32 / 64.0;
            *slot = t * t;
        }
        assert!((sample_curve(&quad, -0.5) - 0.0).abs() < 1e-6);
        assert!((sample_curve(&quad, 1.5) - 1.0).abs() < 1e-6);
        let expected_interp = 0.5 * (quad[16] + quad[17]);
        assert!((sample_curve(&quad, 16.5 / 64.0) - expected_interp).abs() < 1e-6);
        assert_eq!(sample_curve(&quad, f32::NAN), 0.0);
        assert!((sample_curve(&quad, f32::INFINITY) - 1.0).abs() < 1e-6);
        assert!((sample_curve(&quad, f32::NEG_INFINITY) - 0.0).abs() < 1e-6);

        // sample_track interpolates between pose samples and clamps out-of-range inputs.
        let a = MotionPose::transform(0.0, 10.0, 1.0);
        let b = MotionPose::transform(64.0, -54.0, 2.0);
        let track: [MotionPose; 65] = std::array::from_fn(|i| a.lerp(b, i as f32 / 64.0));
        assert!(sample_track(&track, -0.25).approx_eq(a));
        assert!(sample_track(&track, 1.25).approx_eq(b));
        assert!(sample_track(&track, 0.5 / 64.0).approx_eq(a.lerp(b, 0.5 / 64.0)));
        assert!(sample_track(&track, f32::NAN).approx_eq(a));
        assert!(sample_track(&track, f32::INFINITY).approx_eq(b));
        assert_eq!(evaluate_cubic_bezier(f32::NAN, 1.0, 0.36, 1.0, 0.4), 0.4);
        assert_eq!(evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, f32::NAN), 0.0);
        assert_eq!(
            evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, f32::INFINITY),
            1.0
        );

        // Cubic-bezier boundaries, linear fast-path, and exact parametric identity B_y(u) at B_x(u).
        assert_eq!(evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, -0.2), 0.0);
        assert_eq!(evaluate_cubic_bezier(0.22, 1.0, 0.36, 1.0, 1.2), 1.0);
        assert!((evaluate_cubic_bezier(0.25, 0.25, 0.75, 0.75, 0.37) - 0.37).abs() < 1e-6);

        for (x1, y1, x2, y2) in [
            (0.22, 1.0, 0.36, 1.0),
            (0.34, 1.56, 0.64, 1.0),
            (0.0, 0.0, 0.0, 1.0),
        ] {
            for u in [0.15_f32, 0.5, 0.85] {
                let x = cubic_at(x1, x2, u);
                let expected_y = cubic_at(y1, y2, u);
                let actual_y = evaluate_cubic_bezier(x1, y1, x2, y2, x);
                assert!(
                    (actual_y - expected_y).abs() < 1e-4,
                    "bezier({x1},{y1},{x2},{y2}) at x={x} (u={u}): expected {expected_y}, got {actual_y}"
                );
            }
        }
    }
}
