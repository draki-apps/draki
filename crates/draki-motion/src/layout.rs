//! FLIP (First-Last-Invert-Play) layout & shared-element (`layoutId`) transition tracking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use draki_runtime::sync::lock_or_recover;

use crate::spring::{
    ChannelTolerance, PoseStepper, SpringParams, clamp_bounded_step, sanitize_step_dt,
};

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

    /// Returns `false` when any edge is NaN or infinite so layout springs stay finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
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

/// Maximum number of distinct `layout_id` bounds retained concurrently in [`SharedLayoutRegistry`].
/// When full, recording a new key evicts the least-recently-updated entry.
pub const MAX_SHARED_LAYOUT_ENTRIES: usize = 1024;

const NONE: usize = usize::MAX;

#[derive(Debug, Clone)]
enum LayoutSlot {
    Occupied {
        key: Arc<str>,
        rect: LayoutRect,
        prev: usize,
        next: usize,
    },
    Free {
        next_free: usize,
    },
}

#[derive(Debug)]
struct SharedLayoutStore {
    entries: HashMap<Arc<str>, usize>,
    slots: Vec<LayoutSlot>,
    head: usize,
    tail: usize,
    free_head: usize,
}

impl Default for SharedLayoutStore {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            slots: Vec::new(),
            head: NONE,
            tail: NONE,
            free_head: NONE,
        }
    }
}

impl SharedLayoutStore {
    fn clear(&mut self) {
        self.entries.clear();
        self.slots.clear();
        self.head = NONE;
        self.tail = NONE;
        self.free_head = NONE;
    }

    #[inline]
    fn last(&self, layout_id: &str) -> Option<LayoutRect> {
        let &idx = self.entries.get(layout_id)?;
        match &self.slots[idx] {
            LayoutSlot::Occupied { rect, .. } => Some(*rect),
            LayoutSlot::Free { .. } => None,
        }
    }

    fn unlink(&mut self, idx: usize) {
        let (prev, next) = match &mut self.slots[idx] {
            LayoutSlot::Occupied { prev, next, .. } => {
                let p = *prev;
                let n = *next;
                *prev = NONE;
                *next = NONE;
                (p, n)
            }
            LayoutSlot::Free { .. } => return,
        };
        if prev != NONE {
            if let LayoutSlot::Occupied { next: p_next, .. } = &mut self.slots[prev] {
                *p_next = next;
            }
        } else {
            self.head = next;
        }
        if next != NONE {
            if let LayoutSlot::Occupied { prev: n_prev, .. } = &mut self.slots[next] {
                *n_prev = prev;
            }
        } else {
            self.tail = prev;
        }
    }

    fn push_tail(&mut self, idx: usize) {
        let old_tail = self.tail;
        if let LayoutSlot::Occupied { prev, next, .. } = &mut self.slots[idx] {
            *prev = old_tail;
            *next = NONE;
        }
        if old_tail != NONE {
            if let LayoutSlot::Occupied { next, .. } = &mut self.slots[old_tail] {
                *next = idx;
            }
        } else {
            self.head = idx;
        }
        self.tail = idx;
    }

    #[inline]
    fn touch(&mut self, idx: usize) {
        if self.tail == idx {
            return;
        }
        self.unlink(idx);
        self.push_tail(idx);
    }

    fn free_slot(&mut self, idx: usize) -> Option<Arc<str>> {
        let old = std::mem::replace(
            &mut self.slots[idx],
            LayoutSlot::Free {
                next_free: self.free_head,
            },
        );
        self.free_head = idx;
        match old {
            LayoutSlot::Occupied { key, .. } => Some(key),
            LayoutSlot::Free { .. } => None,
        }
    }

    fn remove(&mut self, layout_id: &str) -> Option<Arc<str>> {
        let idx = self.entries.remove(layout_id)?;
        self.unlink(idx);
        self.free_slot(idx)
    }

    fn pop_lru(&mut self) -> Option<Arc<str>> {
        if self.head == NONE {
            return None;
        }
        let oldest_idx = self.head;
        self.unlink(oldest_idx);
        let key = self.free_slot(oldest_idx)?;
        self.entries.remove(key.as_ref());
        Some(key)
    }

    fn record(
        &mut self,
        layout_id: &str,
        rect: LayoutRect,
        max_entries: usize,
    ) -> (Option<LayoutRect>, Option<Arc<str>>) {
        if max_entries == 0 {
            self.clear();
            return (None, None);
        }

        if let Some(&idx) = self.entries.get(layout_id)
            && let LayoutSlot::Occupied {
                rect: slot_rect, ..
            } = &mut self.slots[idx]
        {
            let prev_rect = std::mem::replace(slot_rect, rect);
            self.touch(idx);
            return (Some(prev_rect), None);
        }

        let mut evicted = None;
        while self.entries.len() >= max_entries {
            match self.pop_lru() {
                Some(old_key) => evicted = Some(old_key),
                None => break,
            }
        }

        let key: Arc<str> = Arc::from(layout_id);
        let new_slot = LayoutSlot::Occupied {
            key: Arc::clone(&key),
            rect,
            prev: NONE,
            next: NONE,
        };
        let idx = if self.free_head != NONE {
            let reuse_idx = self.free_head;
            if let LayoutSlot::Free { next_free } = self.slots[reuse_idx] {
                self.free_head = next_free;
            }
            self.slots[reuse_idx] = new_slot;
            reuse_idx
        } else {
            let push_idx = self.slots.len();
            self.slots.push(new_slot);
            push_idx
        };
        self.push_tail(idx);
        self.entries.insert(key, idx);
        (None, evicted)
    }
}

/// Process-wide shared element bounds registry enabling `layoutId` transitions when an element
/// unmounts in one branch (e.g., active tab indicator) and mounts in another.
#[derive(Debug, Default)]
pub struct SharedLayoutRegistry;

static SHARED_BOUNDS: OnceLock<Mutex<SharedLayoutStore>> = OnceLock::new();

impl SharedLayoutRegistry {
    fn store() -> &'static Mutex<SharedLayoutStore> {
        SHARED_BOUNDS.get_or_init(|| Mutex::new(SharedLayoutStore::default()))
    }

    /// Builds a collision-free scoped layout key for multi-window or multi-subtree isolation.
    pub fn scoped_key(scope: &str, layout_id: &str) -> String {
        format!("{}:{scope}:{layout_id}", scope.len())
    }

    /// Records the latest observed bounds for `layout_id` and returns the previous bounds if any.
    pub fn record(layout_id: &str, rect: LayoutRect) -> Option<LayoutRect> {
        if !rect.is_finite() {
            return None;
        }
        let (prev, _evicted) = {
            let mut guard = lock_or_recover(Self::store());
            guard.record(layout_id, rect, MAX_SHARED_LAYOUT_ENTRIES)
        };
        prev
    }

    /// Peeks the last known bounds for `layout_id` without modifying the registry.
    pub fn last(layout_id: &str) -> Option<LayoutRect> {
        let store = SHARED_BOUNDS.get()?;
        let guard = lock_or_recover(store);
        guard.last(layout_id)
    }

    /// Removes the stored bounds for `layout_id`, returning `true` if an entry was removed.
    pub fn remove(layout_id: &str) -> bool {
        let Some(store) = SHARED_BOUNDS.get() else {
            return false;
        };
        let removed_key = {
            let mut guard = lock_or_recover(store);
            guard.remove(layout_id)
        };
        removed_key.is_some()
    }

    /// Returns the number of currently stored `layout_id` entries.
    pub fn len() -> usize {
        let Some(store) = SHARED_BOUNDS.get() else {
            return 0;
        };
        let guard = lock_or_recover(store);
        guard.entries.len()
    }

    /// Returns `true` when no `layout_id` entries are stored.
    pub fn is_empty() -> bool {
        Self::len() == 0
    }

    /// Clears all stored entries (primarily for isolated tests or window resets).
    pub fn clear() {
        if let Some(store) = SHARED_BOUNDS.get() {
            let _old = {
                let mut guard = lock_or_recover(store);
                std::mem::take(&mut *guard)
            };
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
    #[inline]
    pub fn observe(&mut self, rect: LayoutRect, layout_id: Option<&str>) -> bool {
        if !rect.is_finite() || self.last_rect == Some(rect) {
            return false;
        }
        self.observe_changed(rect, layout_id)
    }

    fn observe_changed(&mut self, rect: LayoutRect, layout_id: Option<&str>) -> bool {
        let prev = match self.last_rect {
            Some(r) => Some(r),
            None => layout_id.and_then(SharedLayoutRegistry::last),
        };
        self.last_rect = Some(rect);
        if let Some(id) = layout_id {
            SharedLayoutRegistry::record(id, rect);
        }

        if crate::is_reduced_motion() {
            self.snap_to_identity();
            return false;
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
            self.delta.scale_y = (self.delta.scale_y * (prev.height / rect.height)).clamp(0.2, 5.0);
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
        if crate::is_reduced_motion() {
            self.snap_to_identity();
            return false;
        }
        let px_tol = ChannelTolerance::new(0.08, 0.4);
        let scale_tol = ChannelTolerance::new(0.001, 0.01);
        let mut stepper = PoseStepper::new(spring, sanitize_step_dt(dt));
        let (dx, vx, sdx) = stepper.step(self.delta.dx, 0.0, self.vx, px_tol);
        let (dy, vy, sdy) = stepper.step(self.delta.dy, 0.0, self.vy, px_tol);
        let (sx, vsx, ssx) = clamp_bounded_step(
            stepper.step(self.delta.scale_x, 1.0, self.vsx, scale_tol),
            1.0,
            scale_tol,
            0.01,
            f32::INFINITY,
        );
        let (sy, vsy, ssy) = clamp_bounded_step(
            stepper.step(self.delta.scale_y, 1.0, self.vsy, scale_tol),
            1.0,
            scale_tol,
            0.01,
            f32::INFINITY,
        );

        if sdx && sdy && ssx && ssy {
            self.snap_to_identity();
            return false;
        }

        self.delta = LayoutDelta {
            dx,
            dy,
            scale_x: sx,
            scale_y: sy,
        };
        self.vx = vx;
        self.vy = vy;
        self.vsx = vsx;
        self.vsy = vsy;
        true
    }

    #[inline]
    pub(crate) fn snap_to_identity(&mut self) {
        self.delta = LayoutDelta::IDENTITY;
        self.vx = 0.0;
        self.vy = 0.0;
        self.vsx = 0.0;
        self.vsy = 0.0;
        self.animating = false;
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
            let guard = lock_or_recover(&crate::UNIT_TEST_LOCK);
            crate::set_reduced_motion(false);
            SharedLayoutRegistry::clear();
            Self { _guard: guard }
        }
    }

    impl Drop for SharedLayoutGuard {
        fn drop(&mut self) {
            crate::set_reduced_motion(false);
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

    #[test]
    fn shared_layout_registry_supports_scoped_keys_removal_and_clear() {
        let _g = SharedLayoutGuard::lock();
        assert!(SharedLayoutRegistry::is_empty());
        assert_eq!(SharedLayoutRegistry::len(), 0);

        let win_a = SharedLayoutRegistry::scoped_key("win:a", "tab-pill");
        let win_b = SharedLayoutRegistry::scoped_key("win", "a:tab-pill");
        assert_ne!(
            win_a, win_b,
            "scoped keys must not collide across delimiter boundaries"
        );
        assert_ne!(
            SharedLayoutRegistry::scoped_key("", "1:a"),
            SharedLayoutRegistry::scoped_key("1", "a"),
            "empty scope must not collide with digit-prefixed scope",
        );
        assert_ne!(
            SharedLayoutRegistry::scoped_key("", ":a"),
            SharedLayoutRegistry::scoped_key(":", "a"),
            "empty scope must not collide with delimiter scope",
        );

        let rect_a = LayoutRect::new(10.0, 10.0, 80.0, 32.0);
        let rect_b = LayoutRect::new(200.0, 10.0, 90.0, 32.0);
        assert_eq!(SharedLayoutRegistry::record(&win_a, rect_a), None);
        assert_eq!(SharedLayoutRegistry::record(&win_b, rect_b), None);
        assert_eq!(SharedLayoutRegistry::len(), 2);
        assert!(!SharedLayoutRegistry::is_empty());
        assert_eq!(SharedLayoutRegistry::last(&win_a), Some(rect_a));
        assert_eq!(SharedLayoutRegistry::last(&win_b), Some(rect_b));

        assert!(SharedLayoutRegistry::remove(&win_a));
        assert!(!SharedLayoutRegistry::remove(&win_a));
        assert_eq!(SharedLayoutRegistry::last(&win_a), None);
        assert_eq!(SharedLayoutRegistry::last(&win_b), Some(rect_b));
        assert_eq!(SharedLayoutRegistry::len(), 1);

        SharedLayoutRegistry::clear();
        assert_eq!(SharedLayoutRegistry::len(), 0);
        assert!(SharedLayoutRegistry::is_empty());
    }

    #[test]
    fn shared_layout_registry_bounds_capacity_and_evicts_oldest_updated_entries() {
        let _g = SharedLayoutGuard::lock();

        for idx in 0..MAX_SHARED_LAYOUT_ENTRIES {
            let key = format!("dynamic-card-{idx:04}");
            let rect = LayoutRect::new(idx as f32, 0.0, 40.0, 40.0);
            assert_eq!(SharedLayoutRegistry::record(&key, rect), None);
        }
        assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);

        // Refresh entry 0 so entry 1 becomes the oldest-updated entry.
        let refreshed = LayoutRect::new(999.0, 0.0, 40.0, 40.0);
        assert_eq!(
            SharedLayoutRegistry::record("dynamic-card-0000", refreshed),
            Some(LayoutRect::new(0.0, 0.0, 40.0, 40.0))
        );
        assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);

        // Peeking entry 1 via `last()` must NOT refresh its recency.
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-0001"),
            Some(LayoutRect::new(1.0, 0.0, 40.0, 40.0))
        );

        // Inserting two new keys must evict entries 1 and 2 while retaining entry 0 and entry 3.
        let rect_new_a = LayoutRect::new(1.0, 2.0, 30.0, 30.0);
        let rect_new_b = LayoutRect::new(3.0, 4.0, 30.0, 30.0);
        assert_eq!(
            SharedLayoutRegistry::record("dynamic-card-new-a", rect_new_a),
            None
        );
        assert_eq!(
            SharedLayoutRegistry::record("dynamic-card-new-b", rect_new_b),
            None
        );

        assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-0000"),
            Some(refreshed)
        );
        assert_eq!(SharedLayoutRegistry::last("dynamic-card-0001"), None);
        assert_eq!(SharedLayoutRegistry::last("dynamic-card-0002"), None);
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-0003"),
            Some(LayoutRect::new(3.0, 0.0, 40.0, 40.0))
        );
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-new-a"),
            Some(rect_new_a)
        );
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-new-b"),
            Some(rect_new_b)
        );

        // Removing an entry at capacity frees a slot so the next insert evicts nothing.
        assert!(SharedLayoutRegistry::remove("dynamic-card-new-b"));
        assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES - 1);
        let rect_new_c = LayoutRect::new(5.0, 6.0, 30.0, 30.0);
        assert_eq!(
            SharedLayoutRegistry::record("dynamic-card-new-c", rect_new_c),
            None
        );
        assert_eq!(SharedLayoutRegistry::len(), MAX_SHARED_LAYOUT_ENTRIES);
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-0003"),
            Some(LayoutRect::new(3.0, 0.0, 40.0, 40.0))
        );
        assert_eq!(
            SharedLayoutRegistry::last("dynamic-card-new-c"),
            Some(rect_new_c)
        );
    }

    #[test]
    fn shared_layout_store_handles_zero_capacity_and_slot_reuse() {
        let mut store = SharedLayoutStore::default();
        let rect_a = LayoutRect::new(1.0, 2.0, 10.0, 10.0);
        let rect_b = LayoutRect::new(3.0, 4.0, 20.0, 20.0);
        let rect_c = LayoutRect::new(5.0, 6.0, 30.0, 30.0);

        // Zero capacity clears any existing entries and declines insertion.
        assert_eq!(store.record("a", rect_a, 2).0, None);
        assert_eq!(store.record("b", rect_b, 0).0, None);
        assert!(store.entries.is_empty());
        assert!(store.slots.is_empty());

        // Refreshing "a" makes "b" the LRU entry so inserting "c" evicts "b" and reuses its slot.
        assert_eq!(store.record("a", rect_a, 2).0, None);
        assert_eq!(store.record("b", rect_b, 2).0, None);
        assert_eq!(store.record("a", rect_b, 2).0, Some(rect_a));

        assert_eq!(store.record("c", rect_c, 2).0, None);
        assert_eq!(store.entries.len(), 2);
        assert_eq!(store.slots.len(), 2, "evicted slot must be reused in-place");
        assert!(!store.entries.contains_key("b"));
        assert_eq!(store.last("a"), Some(rect_b));
        assert_eq!(store.last("c"), Some(rect_c));
    }

    #[test]
    fn non_finite_layout_rects_are_ignored() {
        let _g = SharedLayoutGuard::lock();
        let mut tracker = LayoutTracker::new();
        assert!(!tracker.observe(LayoutRect::new(f32::NAN, 1.0, 20.0, 10.0), Some("poison")));
        assert_eq!(SharedLayoutRegistry::last("poison"), None);
        assert!(!tracker.is_animating());

        let good = LayoutRect::new(4.0, 8.0, 40.0, 16.0);
        assert!(!tracker.observe(good, Some("poison")));
        assert_eq!(SharedLayoutRegistry::last("poison"), Some(good));

        assert!(!tracker.observe(
            LayoutRect::new(f32::INFINITY, 8.0, 40.0, 16.0),
            Some("poison")
        ));
        assert_eq!(SharedLayoutRegistry::last("poison"), Some(good));
        assert!(!tracker.is_animating());
        assert!(
            SharedLayoutRegistry::record("poison", LayoutRect::new(1.0, f32::NAN, 2.0, 2.0))
                .is_none()
        );
        assert_eq!(SharedLayoutRegistry::last("poison"), Some(good));
    }

    #[test]
    fn shared_layout_registry_recovers_if_internal_mutex_is_poisoned() {
        let _g = SharedLayoutGuard::lock();
        let seeded = LayoutRect::new(12.0, 24.0, 96.0, 36.0);
        SharedLayoutRegistry::record("poison-survivor", seeded);

        let store = SharedLayoutRegistry::store();
        let join = std::thread::spawn(move || {
            let _guard = lock_or_recover(store);
            panic!("simulated layout mutex holder panic");
        });
        assert!(join.join().is_err());
        assert!(store.is_poisoned());

        assert_eq!(SharedLayoutRegistry::last("poison-survivor"), Some(seeded));
        assert_eq!(SharedLayoutRegistry::len(), 1);
        let updated = LayoutRect::new(48.0, 24.0, 96.0, 96.0);
        assert_eq!(
            SharedLayoutRegistry::record("poison-survivor", updated),
            Some(seeded)
        );
        assert!(SharedLayoutRegistry::remove("poison-survivor"));
        assert!(SharedLayoutRegistry::is_empty());
    }
}
