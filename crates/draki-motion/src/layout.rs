//! FLIP (First-Last-Invert-Play) layout & shared-element (`layoutId`) transition tracking.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use draki_runtime::sync::lock_or_recover;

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

#[derive(Debug, Clone, Copy)]
struct SharedLayoutEntry {
    rect: LayoutRect,
    seq: u64,
}

#[derive(Debug, Default)]
struct SharedLayoutStore {
    next_seq: u64,
    entries: HashMap<Arc<str>, SharedLayoutEntry>,
    by_seq: BTreeMap<u64, Arc<str>>,
}

impl SharedLayoutStore {
    fn clear(&mut self) {
        self.entries.clear();
        self.by_seq.clear();
        self.next_seq = 0;
    }

    fn remove(&mut self, layout_id: &str) -> bool {
        let Some(removed) = self.entries.remove(layout_id) else {
            return false;
        };
        self.by_seq.remove(&removed.seq);
        true
    }

    fn alloc_seq(&mut self) -> u64 {
        if let Some(next) = self.next_seq.checked_add(1) {
            self.next_seq = next;
            return next;
        }
        self.compact_sequences();
        self.next_seq += 1;
        self.next_seq
    }

    fn compact_sequences(&mut self) {
        let mut ordered: Vec<(u64, Arc<str>)> = self
            .entries
            .iter()
            .map(|(k, entry)| (entry.seq, Arc::clone(k)))
            .collect();
        ordered.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        self.by_seq.clear();
        for (idx, (_, key)) in ordered.into_iter().enumerate() {
            let new_seq = (idx as u64) + 1;
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.seq = new_seq;
                self.by_seq.insert(new_seq, key);
            }
        }
        self.next_seq = self.entries.len() as u64;
    }

    fn record(
        &mut self,
        layout_id: &str,
        rect: LayoutRect,
        max_entries: usize,
    ) -> Option<LayoutRect> {
        if max_entries == 0 {
            self.clear();
            return None;
        }

        let seq = self.alloc_seq();
        if let Some(existing) = self.entries.get_mut(layout_id) {
            let prev_rect = existing.rect;
            let prev_seq = existing.seq;
            existing.rect = rect;
            existing.seq = seq;
            let key = self
                .by_seq
                .remove(&prev_seq)
                .unwrap_or_else(|| Arc::from(layout_id));
            self.by_seq.insert(seq, key);
            return Some(prev_rect);
        }

        while self.entries.len() >= max_entries {
            let Some((_, oldest_key)) = self.by_seq.pop_first() else {
                break;
            };
            self.entries.remove(&oldest_key);
        }

        let key: Arc<str> = Arc::from(layout_id);
        self.by_seq.insert(seq, Arc::clone(&key));
        self.entries.insert(key, SharedLayoutEntry { rect, seq });
        None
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
        let mut guard = lock_or_recover(Self::store());
        guard.record(layout_id, rect, MAX_SHARED_LAYOUT_ENTRIES)
    }

    /// Peeks the last known bounds for `layout_id` without modifying the registry.
    pub fn last(layout_id: &str) -> Option<LayoutRect> {
        let store = SHARED_BOUNDS.get()?;
        let guard = lock_or_recover(store);
        guard.entries.get(layout_id).map(|entry| entry.rect)
    }

    /// Removes the stored bounds for `layout_id`, returning `true` if an entry was removed.
    pub fn remove(layout_id: &str) -> bool {
        let Some(store) = SHARED_BOUNDS.get() else {
            return false;
        };
        let mut guard = lock_or_recover(store);
        guard.remove(layout_id)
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
            let mut guard = lock_or_recover(store);
            guard.clear();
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
        if !rect.is_finite() {
            return false;
        }
        if self.last_rect == Some(rect) {
            return false;
        }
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
        let px_tol = ChannelTolerance::new(0.08, 0.4);
        let scale_tol = ChannelTolerance::new(0.001, 0.01);
        let (dx, vx, sdx) = spring.step_scalar(self.delta.dx, 0.0, self.vx, dt, px_tol);
        let (dy, vy, sdy) = spring.step_scalar(self.delta.dy, 0.0, self.vy, dt, px_tol);
        let (sx, vsx, ssx) = spring.step_scalar(self.delta.scale_x, 1.0, self.vsx, dt, scale_tol);
        let (sy, vsy, ssy) = spring.step_scalar(self.delta.scale_y, 1.0, self.vsy, dt, scale_tol);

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
            let guard = lock_or_recover(&LOCK);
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
    fn shared_layout_store_handles_zero_capacity_and_sequence_compaction() {
        let mut store = SharedLayoutStore::default();
        let rect_a = LayoutRect::new(1.0, 2.0, 10.0, 10.0);
        let rect_b = LayoutRect::new(3.0, 4.0, 20.0, 20.0);
        let rect_c = LayoutRect::new(5.0, 6.0, 30.0, 30.0);

        // Zero capacity clears any existing entries and declines insertion.
        assert_eq!(store.record("a", rect_a, 2), None);
        assert_eq!(store.record("b", rect_b, 0), None);
        assert!(store.entries.is_empty());
        assert_eq!(store.next_seq, 0);

        // Force sequence counter to u64::MAX and verify compaction preserves recency order
        // so the oldest entry ("a") is evicted rather than the newly inserted entry ("c").
        assert_eq!(store.record("a", rect_a, 2), None);
        assert_eq!(store.record("b", rect_b, 2), None);
        store.entries.get_mut("a").expect("a").seq = u64::MAX - 1;
        store.entries.get_mut("b").expect("b").seq = u64::MAX;
        store.next_seq = u64::MAX;

        assert_eq!(store.record("c", rect_c, 2), None);
        assert_eq!(store.entries.len(), 2);
        assert!(!store.entries.contains_key("a"));
        assert_eq!(store.entries.get("b").map(|e| e.rect), Some(rect_b));
        assert_eq!(store.entries.get("c").map(|e| e.rect), Some(rect_c));
        assert!(store.entries["b"].seq < store.entries["c"].seq);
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
            let _guard = store.lock().unwrap();
            panic!("simulated layout mutex holder panic");
        });
        assert!(join.join().is_err());
        assert!(store.is_poisoned());

        assert_eq!(SharedLayoutRegistry::last("poison-survivor"), Some(seeded));
        assert_eq!(SharedLayoutRegistry::len(), 1);
        let updated = LayoutRect::new(48.0, 24.0, 96.0, 36.0);
        assert_eq!(
            SharedLayoutRegistry::record("poison-survivor", updated),
            Some(seeded)
        );
        assert!(SharedLayoutRegistry::remove("poison-survivor"));
        assert!(SharedLayoutRegistry::is_empty());
    }
}
