//! Multi-channel animation pose and per-channel velocity types.

/// Epsilon used for floating-point pose equality comparisons.
pub const POSE_EPS: f32 = 1e-4;
/// Epsilon used for layout dimension (width/height) comparisons in logical pixels.
pub const SIZE_EPS: f32 = 0.05;
/// Lower physical bound on animated scale factors to prevent singular affine matrices.
pub(crate) const MIN_SCALE: f32 = 0.001;

/// Complete multi-channel visual & layout pose evaluated by [`crate::MotionController`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotionPose {
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Clockwise rotation in degrees.
    pub rotate: f32,
    /// Clamped opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// Optional animated layout width in logical pixels (`None` preserves intrinsic sizing).
    pub width: Option<f32>,
    /// Optional animated layout height in logical pixels (`None` preserves intrinsic sizing).
    pub height: Option<f32>,
}

impl Default for MotionPose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl MotionPose {
    /// Identity pose with no translation, unit scale, zero rotation, full opacity, and auto size.
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate: 0.0,
        opacity: 1.0,
        width: None,
        height: None,
    };

    /// Convenience constructor for a pose with uniform `scale` and default rotation/opacity/size.
    pub const fn transform(x: f32, y: f32, scale: f32) -> Self {
        Self {
            x,
            y,
            scale_x: scale,
            scale_y: scale,
            rotate: 0.0,
            opacity: 1.0,
            width: None,
            height: None,
        }
    }

    /// Returns `true` when all channels match `other` within tolerance.
    pub fn approx_eq(self, other: Self) -> bool {
        (self.x - other.x).abs() < POSE_EPS
            && (self.y - other.y).abs() < POSE_EPS
            && (self.scale_x - other.scale_x).abs() < POSE_EPS
            && (self.scale_y - other.scale_y).abs() < POSE_EPS
            && (self.rotate - other.rotate).abs() < POSE_EPS
            && (self.opacity - other.opacity).abs() < POSE_EPS
            && opt_approx_eq(self.width, other.width, SIZE_EPS)
            && opt_approx_eq(self.height, other.height, SIZE_EPS)
    }

    /// Returns `true` when 2D affine transform channels (`x`, `y`, `scale_x`, `scale_y`, `rotate`)
    /// are all identity.
    pub fn is_transform_identity(self) -> bool {
        self.x.abs() < POSE_EPS
            && self.y.abs() < POSE_EPS
            && (self.scale_x - 1.0).abs() < POSE_EPS
            && (self.scale_y - 1.0).abs() < POSE_EPS
            && self.rotate.abs() < POSE_EPS
    }

    /// Returns `true` when the entire pose is visually & geometrically identity.
    pub fn is_identity(self) -> bool {
        self.is_transform_identity()
            && (self.opacity - 1.0).abs() < POSE_EPS
            && self.width.is_none()
            && self.height.is_none()
    }

    /// Returns `true` when either animated `width` or `height` changed meaningfully from `other`.
    pub fn layout_size_changed(self, other: Self) -> bool {
        !opt_approx_eq(self.width, other.width, SIZE_EPS)
            || !opt_approx_eq(self.height, other.height, SIZE_EPS)
    }

    /// Returns `true` when this pose animates layout width or height.
    pub fn has_layout_size(self) -> bool {
        self.width.is_some() || self.height.is_some()
    }

    /// Linearly interpolates every channel between `self` and `other` at parameter `t`.
    /// Note: `t` may overshoot outside `0.0..=1.0` (e.g., back/spring curves); opacity and
    /// layout dimensions are clamped to safe physical bounds (`opacity` in `0..=1`, sizes >= `0`).
    pub fn lerp(self, other: Self, t: f32) -> Self {
        if !t.is_finite() {
            let end = if t.is_infinite() && t.is_sign_positive() {
                other
            } else {
                self
            };
            return end.sanitized();
        }
        if t == 1.0 && other.all_channels_finite() {
            return Self {
                x: other.x,
                y: other.y,
                scale_x: other.scale_x.max(MIN_SCALE),
                scale_y: other.scale_y.max(MIN_SCALE),
                rotate: other.rotate,
                opacity: clamp_unit_nan_safe(other.opacity),
                width: lerp_opt_nonneg(self.width, other.width, 1.0),
                height: lerp_opt_nonneg(self.height, other.height, 1.0),
            };
        }
        Self {
            x: lerp_f32(self.x, other.x, t),
            y: lerp_f32(self.y, other.y, t),
            scale_x: lerp_f32(self.scale_x, other.scale_x, t).max(MIN_SCALE),
            scale_y: lerp_f32(self.scale_y, other.scale_y, t).max(MIN_SCALE),
            rotate: lerp_f32(self.rotate, other.rotate, t),
            opacity: clamp_unit_nan_safe(lerp_f32(self.opacity, other.opacity, t)),
            width: lerp_opt_nonneg(self.width, other.width, t),
            height: lerp_opt_nonneg(self.height, other.height, t),
        }
    }

    #[inline]
    fn all_channels_finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.scale_x.is_finite()
            && self.scale_y.is_finite()
            && self.rotate.is_finite()
            && self.opacity.is_finite()
            && self.width.is_none_or(f32::is_finite)
            && self.height.is_none_or(f32::is_finite)
    }

    #[inline]
    pub(crate) fn sanitized(self) -> Self {
        Self {
            x: sanitize_channel(self.x, 0.0),
            y: sanitize_channel(self.y, 0.0),
            scale_x: sanitize_channel(self.scale_x, 1.0).max(MIN_SCALE),
            scale_y: sanitize_channel(self.scale_y, 1.0).max(MIN_SCALE),
            rotate: sanitize_channel(self.rotate, 0.0),
            opacity: clamp_unit_nan_safe(self.opacity),
            width: self.width.map(|w| w.max(0.0)),
            height: self.height.map(|h| h.max(0.0)),
        }
    }

    /// Returns a copy of `self` with an additional translation delta applied (used for FLIP).
    pub fn with_offset(mut self, dx: f32, dy: f32) -> Self {
        self.x += dx;
        self.y += dy;
        self
    }

    /// Returns `true` if the element is effectively invisible or collapsed to zero size.
    pub fn is_collapsed_or_hidden(self) -> bool {
        self.opacity <= 0.001
            || self.width.is_some_and(|w| w <= 0.5)
            || self.height.is_some_and(|h| h <= 0.5)
    }
}

/// Per-channel velocity state (units per second) preserved across spring retargets.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MotionVelocity {
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotate: f32,
    pub opacity: f32,
    pub width: f32,
    pub height: f32,
}

impl MotionVelocity {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        scale_x: 0.0,
        scale_y: 0.0,
        rotate: 0.0,
        opacity: 0.0,
        width: 0.0,
        height: 0.0,
    };

    /// Returns `true` when every channel's speed is effectively zero.
    pub fn is_settled(self, vel_eps: f32) -> bool {
        self.x.abs() < vel_eps
            && self.y.abs() < vel_eps
            && self.scale_x.abs() < vel_eps * 0.02
            && self.scale_y.abs() < vel_eps * 0.02
            && self.rotate.abs() < vel_eps
            && self.opacity.abs() < vel_eps * 0.02
            && self.width.abs() < vel_eps
            && self.height.abs() < vel_eps
    }
}

#[inline(always)]
fn clamp_unit_nan_safe(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else if v.is_infinite() && v.is_sign_positive() {
        1.0
    } else {
        0.0
    }
}

#[inline(always)]
fn sanitize_channel(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

#[inline(always)]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline(always)]
fn lerp_opt_nonneg(a: Option<f32>, b: Option<f32>, t: f32) -> Option<f32> {
    match (a, b) {
        (Some(va), Some(vb)) => Some(lerp_f32(va, vb, t).max(0.0)),
        (Some(va), None) => Some(va.max(0.0)),
        (None, Some(vb)) => Some(vb.max(0.0)),
        (None, None) => None,
    }
}

#[inline]
fn opt_approx_eq(a: Option<f32>, b: Option<f32>, eps: f32) -> bool {
    match (a, b) {
        (Some(va), Some(vb)) => (va - vb).abs() < eps,
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_lerp_clamps_opacity_and_layout_dimensions() {
        let a = MotionPose {
            x: 0.0,
            y: 10.0,
            scale_x: 0.9,
            scale_y: 0.9,
            rotate: -15.0,
            opacity: 0.0,
            width: Some(48.0),
            height: None,
        };
        let b = MotionPose {
            x: 20.0,
            y: 0.0,
            scale_x: 1.1,
            scale_y: 1.1,
            rotate: 15.0,
            opacity: 1.0,
            width: Some(224.0),
            height: None,
        };
        let mid = a.lerp(b, 0.5);
        assert!(mid.approx_eq(MotionPose {
            x: 10.0,
            y: 5.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate: 0.0,
            opacity: 0.5,
            width: Some(136.0),
            height: None,
        }));

        // Positive overshoot preserves translation/scale overshoot while clamping opacity to 1.0.
        let over = a.lerp(b, 1.2);
        assert!((over.x - 24.0).abs() < 1e-4);
        assert!((over.scale_x - 1.14).abs() < 1e-4);
        assert_eq!(over.opacity, 1.0);
        assert!((over.width.unwrap() - (48.0 + 176.0 * 1.2)).abs() < 1e-3);

        // Negative undershoot clamps width >= 0.0, opacity >= 0.0, and scale >= 0.001.
        let under = a.lerp(b, -5.0);
        assert_eq!(under.opacity, 0.0);
        assert_eq!(under.width, Some(0.0));
        assert_eq!(under.scale_x, 0.001);
        assert_eq!(under.scale_y, 0.001);

        // Mixed Some/None preserves non-negative layout size; collapsed/hidden thresholds & layout_size_changed.
        let mixed = MotionPose {
            width: Some(-10.0),
            height: None,
            ..MotionPose::IDENTITY
        }
        .lerp(
            MotionPose {
                width: None,
                height: Some(80.0),
                ..MotionPose::IDENTITY
            },
            0.5,
        );
        assert_eq!(mixed.width, Some(0.0));
        assert_eq!(mixed.height, Some(80.0));
        assert!(mixed.is_collapsed_or_hidden());
        assert!(
            MotionPose {
                opacity: 0.001,
                ..MotionPose::IDENTITY
            }
            .is_collapsed_or_hidden()
        );
        assert!(
            !MotionPose {
                opacity: 0.5,
                width: Some(1.0),
                ..MotionPose::IDENTITY
            }
            .is_collapsed_or_hidden()
        );
        assert!(a.layout_size_changed(b));
        assert!(!MotionPose::IDENTITY.layout_size_changed(MotionPose::transform(5.0, 2.0, 1.2)));
        assert!(MotionVelocity::ZERO.is_settled(0.1));
        assert!(
            !MotionVelocity {
                width: 0.5,
                ..MotionVelocity::ZERO
            }
            .is_settled(0.1)
        );
    }
}
