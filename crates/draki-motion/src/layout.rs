//! FLIP (First-Last-Invert-Play) layout & shared-element (`layoutId`) transition tracking.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::spring::{ChannelTolerance, SpringParams};

/// Engine-agnostic logical pixel rectangle reported by layout passes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayoutRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LayoutRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn moved_from(self, prev: Self) -> bool {
        (self.x - prev.x).abs() > 0.5 || (self.y - prev.y).abs() > 0.5
    }

    pub fn resized_from(self, prev: Self) -> bool {
        (self.width - prev.width).abs() > 0.5 || (self.height - prev.height).abs() > 0.5
    }
}

/// Instantaneous visual inverse transform produced by [`LayoutTracker`] to glide a moved
/// or resized element from its previous bounds to its new bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutDelta {
    pub dx: f32,
    pub dy: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl Default for LayoutDelta {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl LayoutDelta {
    pub const IDENTITY: Self = Self {
        dx: 0.0,
        dy: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
    };

    pub fn is_identity(self) -> bool {
        self.dx.abs() < 0.05
            && self.dy.abs() < 0.05
            && (self.scale_x - 1.0).abs() < 1e-3
            && (self.scale_y - 1.0).abs() < 1e-3
    }
}

/// Process-wide shared element bounds registry enabling `layoutId` transitions when an element
/// unmounts in one branch (e.g., active tab indicator) and mounts in another.
#[derive(Debug, Default)]
pub struct SharedLayoutRegistry;

static SHARED_BOUNDS: OnceLock<Mutex<HashMap<String, LayoutRect>>> = OnceLock::new();

impl SharedLayoutRegistry {
    fn map() -> &'static Mutex<HashMap<String, LayoutRect>> {
        SHARED_BOUNDS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Records the latest observed bounds for `layout_id` and returns the previous bounds if any.
    pub fn record(layout_id: &str, rect: LayoutRect) -> Option<LayoutRect> {
        let mut guard = Self::map()
            .lock()
            .expect("shared layout registry mutex poisoned");
        guard.insert(layout_id.to_string(), rect)
    }

    /// Peeks the last known bounds for `layout_id` without modifying the registry.
    pub fn last(layout_id: &str) -> Option<LayoutRect> {
        let guard = Self::map()
            .lock()
            .expect("shared layout registry mutex poisoned");
        guard.get(layout_id).copied()
    }

    /// Clears all stored entries (primarily for isolated tests).
    pub fn clear() {
        if let Some(m) = SHARED_BOUNDS.get() {
            m.lock()
                .expect("shared layout registry mutex poisoned")
                .clear();
        }
    }
}

/// Per-widget FLIP spring tracker driving smooth position & scale transitions when layout
/// geometry changes across frames or shared `layout_id` mounts.
#[derive(Debug, Clone)]
pub struct LayoutTracker {
    last_rect: Option<LayoutRect>,
    delta: LayoutDelta,
    vx: f32,
    vy: f32,
    vsx: f32,
    vsy: f32,
    animating: bool,
}

impl Default for LayoutTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl LayoutTracker {
    pub const fn new() -> Self {
        Self {
            last_rect: None,
            delta: LayoutDelta::IDENTITY,
            vx: 0.0,
            vy: 0.0,
            vsx: 0.0,
            vsy: 0.0,
            animating: false,
        }
    }

    /// Observes the element's new layout rectangle; returns `true` if a new FLIP animation started.
    pub fn observe(&mut self, rect: LayoutRect, layout_id: Option<&str>) -> bool {
        let prev = match self.last_rect {
            Some(r) => Some(r),
            None => layout_id.and_then(SharedLayoutRegistry::last),
        };
        self.last_rect = Some(rect);
        if let Some(id) = layout_id {
            SharedLayoutRegistry::record(id, rect);
        }

        let Some(prev) = prev else {
            return false;
        };

        let moved = rect.moved_from(prev);
        let resized = rect.resized_from(prev);
        if !moved && !resized {
            return false;
        }

        // Accumulate onto any in-flight delta so rapid layout shifts remain continuous.
        let prev_cx = prev.x + prev.width * 0.5;
        let prev_cy = prev.y + prev.height * 0.5;
        let next_cx = rect.x + rect.width * 0.5;
        let next_cy = rect.y + rect.height * 0.5;

        self.delta.dx += prev_cx - next_cx;
        self.delta.dy += prev_cy - next_cy;
        if rect.width > 1.0 && prev.width > 1.0 {
            self.delta.scale_x = (self.delta.scale_x * (prev.width / rect.width)).clamp(0.2, 5.0);
        }
        if rect.height > 1.0 && prev.height > 1.0 {
            self.delta.scale_y =
                (self.delta.scale_y * (prev.height / rect.height)).clamp(0.2, 5.0);
        }
        self.animating = !self.delta.is_identity();
        self.animating
    }

    /// Advances the FLIP inverse transform back to identity using `spring`.
    /// Returns `true` while still animating.
    pub fn tick(&mut self, spring: SpringParams, dt: f32) -> bool {
        if !self.animating {
            return false;
        }
        let px_tol = ChannelTolerance::new(0.08, 0.4);
        let scale_tol = ChannelTolerance::new(0.001, 0.01);
        let (dx, vx, sdx) = spring.step_scalar(self.delta.dx, 0.0, self.vx, dt, px_tol);
        let (dy, vy, sdy) = spring.step_scalar(self.delta.dy, 0.0, self.vy, dt, px_tol);
        let (sx, vsx, ssx) =
            spring.step_scalar(self.delta.scale_x, 1.0, self.vsx, dt, scale_tol);
        let (sy, vsy, ssy) =
            spring.step_scalar(self.delta.scale_y, 1.0, self.vsy, dt, scale_tol);

        self.delta = LayoutDelta {
            dx,
            dy,
            scale_x: sx.max(0.01),
            scale_y: sy.max(0.01),
        };
        self.vx = vx;
        self.vy = vy;
        self.vsx = vsx;
        self.vsy = vsy;
        self.animating = !(sdx && sdy && ssx && ssy);
        self.animating
    }

    #[inline]
    pub fn delta(&self) -> LayoutDelta {
        self.delta
    }

    #[inline]
    pub fn is_animating(&self) -> bool {
        self.animating
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    struct SharedLayoutGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl SharedLayoutGuard {
        fn lock() -> Self {
            static LOCK: Mutex<()> = Mutex::new(());
            let guard = LOCK.lock().expect("shared layout test lock poisoned");
            SharedLayoutRegistry::clear();
            Self { _guard: guard }
        }
    }

    impl Drop for SharedLayoutGuard {
        fn drop(&mut self) {
            SharedLayoutRegistry::clear();
        }
    }

    #[test]
    fn flip_tracker_inverts_shared_layout_jump_and_springs_to_identity() {
        let _g = SharedLayoutGuard::lock();
        let id = "test-shared-tab-pill";
        SharedLayoutRegistry::record(id, LayoutRect::new(10.0, 20.0, 80.0, 32.0));

        let mut tracker = LayoutTracker::new();
        assert!(tracker.observe(LayoutRect::new(130.0, 20.0, 120.0, 32.0), Some(id)));
        // Center moved +140px (from 50 to 190), so inverse dx starts at -140px.
        assert!((tracker.delta().dx - (-140.0)).abs() < 1e-3);
        assert!((tracker.delta().scale_x - (80.0 / 120.0)).abs() < 1e-3);

        let mut settled = false;
        for _ in 0..240 {
            if !tracker.tick(SpringParams::SIDEBAR, 1.0 / 60.0) {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert!(tracker.delta().is_identity());
    }

    #[test]
    fn flip_tracker_suppresses_first_mount_jitter_and_clamps_extreme_scale_jumps() {
        let _g = SharedLayoutGuard::lock();
        let mut tracker = LayoutTracker::new();

        // First observation records baseline without animating.
        assert!(!tracker.observe(LayoutRect::new(0.0, 0.0, 100.0, 40.0), None));
        assert!(!tracker.is_animating());

        // Sub-0.5px layout rounding jitter must not trigger a FLIP spring.
        assert!(!tracker.observe(LayoutRect::new(0.3, -0.2, 100.4, 39.8), None));
        assert!(!tracker.is_animating());

        // Extreme resize clamps scale ratio safely within [0.2, 5.0] and accumulates mid-flight deltas.
        assert!(tracker.observe(LayoutRect::new(50.0, 0.0, 5.0, 40.0), None));
        assert_eq!(tracker.delta().scale_x, 5.0);

        // Zero-width element skips division by zero while still inverting translation.
        assert!(tracker.observe(LayoutRect::new(100.0, 0.0, 0.0, 40.0), None));
        assert!(tracker.delta().scale_x.is_finite());
        assert!(tracker.delta().dx.is_finite());
    }
}
