//! Shared lightweight chart debug registry decoupling UI chart renderers from DevTools.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

/// Per-chart visual flag overrides applied live from DevTools.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChartOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_grid: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_axes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_legend: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_tooltip: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smooth: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animate: Option<bool>,
}

impl ChartOverride {
    pub fn merge_from(&mut self, patch: ChartOverride) {
        if patch.show_grid.is_some() {
            self.show_grid = patch.show_grid;
        }
        if patch.show_axes.is_some() {
            self.show_axes = patch.show_axes;
        }
        if patch.show_legend.is_some() {
            self.show_legend = patch.show_legend;
        }
        if patch.show_tooltip.is_some() {
            self.show_tooltip = patch.show_tooltip;
        }
        if patch.smooth.is_some() {
            self.smooth = patch.smooth;
        }
        if patch.animate.is_some() {
            self.animate = patch.animate;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.show_grid.is_none()
            && self.show_axes.is_none()
            && self.show_legend.is_none()
            && self.show_tooltip.is_none()
            && self.smooth.is_none()
            && self.animate.is_none()
    }
}

/// Runtime data and aggregate stats for a single rendered chart series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveChartSeries {
    pub label: String,
    pub color: String,
    pub values: Vec<f32>,
    pub min: f32,
    pub max: f32,
    pub avg: f32,
    pub sum: f32,
}

/// Snapshot of a rendered chart reported by the active GUI engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveChartSnapshot {
    pub chart_id: String,
    pub chart_type: String,
    pub labels: Vec<String>,
    pub series: Vec<LiveChartSeries>,
    pub smooth: bool,
    pub show_grid: bool,
    pub show_axes: bool,
    pub show_legend: bool,
    pub show_tooltip: bool,
    pub animate: bool,
}

/// Maximum number of distinct live chart snapshots retained in memory at once.
/// When full, inserting a new chart evicts the least-recently-updated entry.
pub const MAX_LIVE_CHARTS: usize = 256;

struct LiveChartEntry {
    snapshot: LiveChartSnapshot,
    seq: u64,
}

#[derive(Default)]
struct LiveChartsRegistry {
    next_seq: u64,
    entries: BTreeMap<String, LiveChartEntry>,
}

impl LiveChartsRegistry {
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
        let mut ordered: Vec<(u64, String)> = self
            .entries
            .iter()
            .map(|(k, entry)| (entry.seq, k.clone()))
            .collect();
        ordered.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (idx, (_, key)) in ordered.into_iter().enumerate() {
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.seq = (idx as u64) + 1;
            }
        }
        self.next_seq = self.entries.len() as u64;
    }

    fn upsert(&mut self, snapshot: LiveChartSnapshot, max_entries: usize) {
        if max_entries == 0 {
            self.entries.clear();
            self.next_seq = 0;
            return;
        }

        let seq = self.alloc_seq();
        if let Some(existing) = self.entries.get_mut(&snapshot.chart_id) {
            existing.snapshot = snapshot;
            existing.seq = seq;
            return;
        }

        while self.entries.len() >= max_entries {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&oldest_key);
        }

        let chart_id = snapshot.chart_id.clone();
        self.entries
            .insert(chart_id, LiveChartEntry { snapshot, seq });
    }
}

/// Maximum distinct chart overrides retained in memory.
/// When full, inserting a new chart evicts the least-recently-updated entry.
pub const MAX_CHART_OVERRIDES: usize = 256;

struct ChartOverrideEntry {
    patch: ChartOverride,
    seq: u64,
}

#[derive(Default)]
struct ChartOverrideRegistry {
    next_seq: u64,
    entries: BTreeMap<String, ChartOverrideEntry>,
}

impl ChartOverrideRegistry {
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
        let mut ordered: Vec<(u64, String)> = self
            .entries
            .iter()
            .map(|(k, entry)| (entry.seq, k.clone()))
            .collect();
        ordered.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (idx, (_, key)) in ordered.into_iter().enumerate() {
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.seq = (idx as u64) + 1;
            }
        }
        self.next_seq = self.entries.len() as u64;
    }

    fn upsert(&mut self, chart_id: String, patch: ChartOverride, max_entries: usize) {
        if max_entries == 0 {
            self.entries.clear();
            self.next_seq = 0;
            return;
        }
        let seq = self.alloc_seq();
        if let Some(existing) = self.entries.get_mut(&chart_id) {
            existing.patch.merge_from(patch);
            existing.seq = seq;
            return;
        }
        while self.entries.len() >= max_entries {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.seq)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.entries.remove(&oldest_key);
        }
        self.entries
            .insert(chart_id, ChartOverrideEntry { patch, seq });
    }
}

static HAS_CHART_OVERRIDES: AtomicBool = AtomicBool::new(false);
static HAS_LIVE_CHARTS: AtomicBool = AtomicBool::new(false);
static ACTIVE_CHART_DEBUG_COUNT: AtomicUsize = AtomicUsize::new(0);
const CHART_DEBUG_OVERRIDE_AUTO: u8 = 0;
const CHART_DEBUG_OVERRIDE_INACTIVE: u8 = 1;
const CHART_DEBUG_OVERRIDE_ACTIVE: u8 = 2;
static CHART_DEBUG_OVERRIDE: AtomicU8 = AtomicU8::new(CHART_DEBUG_OVERRIDE_AUTO);

/// Increments the global active chart-debug consumer refcount (called when a DevTools hub activates).
pub fn increment_active_chart_debug() {
    ACTIVE_CHART_DEBUG_COUNT.fetch_add(1, Ordering::AcqRel);
}

/// Decrements the global active chart-debug consumer refcount, saturating at zero.
pub fn decrement_active_chart_debug() {
    let mut current = ACTIVE_CHART_DEBUG_COUNT.load(Ordering::Relaxed);
    while current > 0 {
        match ACTIVE_CHART_DEBUG_COUNT.compare_exchange_weak(
            current,
            current - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(actual) => current = actual,
        }
    }
}

/// Returns the current global active chart-debug consumer refcount.
#[inline]
pub fn active_chart_debug_count() -> usize {
    ACTIVE_CHART_DEBUG_COUNT.load(Ordering::Acquire)
}

/// Explicitly forces global chart-debug snapshot reporting on or off (for isolated widget unit tests).
/// Call [`reset_chart_debug_active`] to restore automatic refcount-driven gating.
pub fn set_chart_debug_active(active: bool) {
    let mode = if active {
        CHART_DEBUG_OVERRIDE_ACTIVE
    } else {
        CHART_DEBUG_OVERRIDE_INACTIVE
    };
    CHART_DEBUG_OVERRIDE.store(mode, Ordering::Release);
}

/// Restores automatic refcount-driven chart-debug gating after [`set_chart_debug_active`].
pub fn reset_chart_debug_active() {
    CHART_DEBUG_OVERRIDE.store(CHART_DEBUG_OVERRIDE_AUTO, Ordering::Release);
}

/// Fast atomic gate checked by chart widgets before building or locking [`LiveChartSnapshot`]s.
#[inline(always)]
pub fn is_chart_debug_active() -> bool {
    match CHART_DEBUG_OVERRIDE.load(Ordering::Relaxed) {
        CHART_DEBUG_OVERRIDE_AUTO => ACTIVE_CHART_DEBUG_COUNT.load(Ordering::Relaxed) > 0,
        CHART_DEBUG_OVERRIDE_ACTIVE => true,
        _ => false,
    }
}

fn overrides_store() -> &'static RwLock<ChartOverrideRegistry> {
    static STORE: OnceLock<RwLock<ChartOverrideRegistry>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(ChartOverrideRegistry::default()))
}

fn live_charts_store() -> &'static RwLock<LiveChartsRegistry> {
    static STORE: OnceLock<RwLock<LiveChartsRegistry>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(LiveChartsRegistry::default()))
}

pub fn set_chart_override(chart_id: String, patch: ChartOverride) {
    let mut reg = overrides_store().write().unwrap_or_else(|e| e.into_inner());
    reg.upsert(chart_id, patch, MAX_CHART_OVERRIDES);
    HAS_CHART_OVERRIDES.store(!reg.entries.is_empty(), Ordering::Release);
}

pub fn clear_chart_override(chart_id: Option<&str>) {
    let mut reg = overrides_store().write().unwrap_or_else(|e| e.into_inner());
    match chart_id {
        Some(id) => {
            reg.entries.remove(id);
        }
        None => {
            reg.entries.clear();
            reg.next_seq = 0;
        }
    }
    HAS_CHART_OVERRIDES.store(!reg.entries.is_empty(), Ordering::Release);
}

pub fn get_chart_override(chart_id: &str) -> Option<ChartOverride> {
    if !HAS_CHART_OVERRIDES.load(Ordering::Acquire) {
        return None;
    }
    let reg = overrides_store().read().unwrap_or_else(|e| e.into_inner());
    reg.entries.get(chart_id).map(|entry| entry.patch.clone())
}

pub fn all_chart_overrides() -> BTreeMap<String, ChartOverride> {
    let reg = overrides_store().read().unwrap_or_else(|e| e.into_inner());
    reg.entries
        .iter()
        .map(|(id, entry)| (id.clone(), entry.patch.clone()))
        .collect()
}

pub fn report_live_chart(snapshot: LiveChartSnapshot) {
    let mut reg = live_charts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    reg.upsert(snapshot, MAX_LIVE_CHARTS);
    HAS_LIVE_CHARTS.store(!reg.entries.is_empty(), Ordering::Release);
}

pub fn live_charts() -> Vec<LiveChartSnapshot> {
    if !HAS_LIVE_CHARTS.load(Ordering::Acquire) {
        return Vec::new();
    }
    let reg = live_charts_store()
        .read()
        .unwrap_or_else(|e| e.into_inner());
    reg.entries.values().map(|e| e.snapshot.clone()).collect()
}

/// Removes a single live chart snapshot by `chart_id` (e.g. when a chart unmounts).
/// Returns `true` if an entry was present and removed.
pub fn remove_live_chart(chart_id: &str) -> bool {
    if !HAS_LIVE_CHARTS.load(Ordering::Acquire) {
        return false;
    }
    let mut reg = live_charts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let removed = reg.entries.remove(chart_id).is_some();
    if removed {
        HAS_LIVE_CHARTS.store(!reg.entries.is_empty(), Ordering::Release);
    }
    removed
}

pub fn clear_live_charts() {
    let mut reg = live_charts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    reg.entries.clear();
    reg.next_seq = 0;
    HAS_LIVE_CHARTS.store(false, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    static CHART_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ChartDebugTestGuard {
        _guard: MutexGuard<'static, ()>,
    }

    impl ChartDebugTestGuard {
        fn lock() -> Self {
            // Recover from test-lock poisoning so one panicking test cannot cascade-fail siblings.
            let guard = CHART_TEST_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            overrides_store().clear_poison();
            live_charts_store().clear_poison();
            clear_chart_override(None);
            clear_live_charts();
            reset_chart_debug_active();
            ACTIVE_CHART_DEBUG_COUNT.store(0, Ordering::Release);
            Self { _guard: guard }
        }
    }

    impl Drop for ChartDebugTestGuard {
        fn drop(&mut self) {
            overrides_store().clear_poison();
            live_charts_store().clear_poison();
            clear_chart_override(None);
            clear_live_charts();
            reset_chart_debug_active();
            ACTIVE_CHART_DEBUG_COUNT.store(0, Ordering::Release);
        }
    }

    fn sample_snapshot(id: &str) -> LiveChartSnapshot {
        LiveChartSnapshot {
            chart_id: id.to_string(),
            chart_type: "line".to_string(),
            labels: vec!["Mon".into(), "Tue".into()],
            series: vec![LiveChartSeries {
                label: "p95".into(),
                color: "#38bdf8".into(),
                values: vec![12.0, 18.0],
                min: 12.0,
                max: 18.0,
                avg: 15.0,
                sum: 30.0,
            }],
            smooth: true,
            show_grid: true,
            show_axes: true,
            show_legend: false,
            show_tooltip: true,
            animate: true,
        }
    }

    #[test]
    fn chart_overrides_merge_and_clear() {
        let _guard = ChartDebugTestGuard::lock();

        set_chart_override(
            "chart-revenue".to_string(),
            ChartOverride {
                show_grid: Some(false),
                smooth: Some(true),
                ..Default::default()
            },
        );
        set_chart_override(
            "chart-revenue".to_string(),
            ChartOverride {
                show_legend: Some(true),
                ..Default::default()
            },
        );

        let merged = get_chart_override("chart-revenue").expect("override should exist");
        assert_eq!(merged.show_grid, Some(false));
        assert_eq!(merged.smooth, Some(true));
        assert_eq!(merged.show_legend, Some(true));
        assert_eq!(merged.show_axes, None);

        set_chart_override(
            "chart-users".to_string(),
            ChartOverride {
                animate: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(all_chart_overrides().len(), 2);

        clear_chart_override(Some("chart-revenue"));
        assert!(get_chart_override("chart-revenue").is_none());
        assert!(get_chart_override("chart-users").is_some());

        clear_chart_override(None);
        assert!(all_chart_overrides().is_empty());
    }

    #[test]
    fn live_chart_reporting_upserts_removes_and_clears() {
        let _guard = ChartDebugTestGuard::lock();

        let snap = sample_snapshot("chart-latency");

        report_live_chart(snap.clone());
        let charts = live_charts();
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0], snap);

        let mut updated = snap;
        updated.smooth = false;
        report_live_chart(updated);
        let charts = live_charts();
        assert_eq!(charts.len(), 1);
        assert!(!charts[0].smooth);

        report_live_chart(sample_snapshot("chart-memory"));
        assert_eq!(live_charts().len(), 2);

        assert!(remove_live_chart("chart-latency"));
        assert!(!remove_live_chart("chart-latency"));
        let remaining = live_charts();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].chart_id, "chart-memory");

        clear_live_charts();
        assert!(live_charts().is_empty());
    }

    #[test]
    fn live_chart_registry_evicts_oldest_updated_entries_at_capacity() {
        let _guard = ChartDebugTestGuard::lock();

        // Insert a lexicographically-high key first to prove eviction follows monotonic update
        // sequence rather than BTreeMap key order.
        report_live_chart(sample_snapshot("z-first-inserted"));
        for idx in 0..(MAX_LIVE_CHARTS - 1) {
            report_live_chart(sample_snapshot(&format!("chart-{idx:04}")));
        }
        assert_eq!(live_charts().len(), MAX_LIVE_CHARTS);

        // Inserting one new chart must evict "z-first-inserted" (oldest seq), not "chart-0000".
        report_live_chart(sample_snapshot("chart-new-a"));
        let after_first = live_charts();
        assert_eq!(after_first.len(), MAX_LIVE_CHARTS);
        assert!(!after_first.iter().any(|s| s.chart_id == "z-first-inserted"));
        assert!(after_first.iter().any(|s| s.chart_id == "chart-0000"));
        assert!(after_first.iter().any(|s| s.chart_id == "chart-new-a"));

        // Refresh chart-0000 so chart-0001 becomes the oldest-updated entry.
        let mut refreshed = sample_snapshot("chart-0000");
        refreshed.smooth = false;
        report_live_chart(refreshed);
        assert_eq!(live_charts().len(), MAX_LIVE_CHARTS);

        // Inserting another new chart evicts chart-0001 while keeping refreshed chart-0000.
        report_live_chart(sample_snapshot("chart-new-b"));
        let after_second = live_charts();
        assert_eq!(after_second.len(), MAX_LIVE_CHARTS);
        assert!(
            after_second
                .iter()
                .any(|s| s.chart_id == "chart-0000" && !s.smooth)
        );
        assert!(!after_second.iter().any(|s| s.chart_id == "chart-0001"));
        assert!(after_second.iter().any(|s| s.chart_id == "chart-0002"));
        assert!(after_second.iter().any(|s| s.chart_id == "chart-new-b"));

        // Removing an entry at capacity frees a slot so inserting another chart evicts nothing.
        assert!(remove_live_chart("chart-new-b"));
        assert_eq!(live_charts().len(), MAX_LIVE_CHARTS - 1);
        report_live_chart(sample_snapshot("chart-new-c"));
        let after_remove = live_charts();
        assert_eq!(after_remove.len(), MAX_LIVE_CHARTS);
        assert!(after_remove.iter().any(|s| s.chart_id == "chart-0002"));
        assert!(after_remove.iter().any(|s| s.chart_id == "chart-new-c"));
    }

    #[test]
    fn chart_override_registry_evicts_oldest_updated_entries_at_capacity() {
        let _guard = ChartDebugTestGuard::lock();
        clear_chart_override(None);

        set_chart_override(
            "z-first".to_string(),
            ChartOverride {
                show_grid: Some(false),
                ..Default::default()
            },
        );
        for idx in 0..(MAX_CHART_OVERRIDES - 1) {
            set_chart_override(
                format!("chart-{idx:04}"),
                ChartOverride {
                    smooth: Some(true),
                    ..Default::default()
                },
            );
        }
        assert_eq!(all_chart_overrides().len(), MAX_CHART_OVERRIDES);

        set_chart_override(
            "chart-new".to_string(),
            ChartOverride {
                animate: Some(false),
                ..Default::default()
            },
        );
        let after = all_chart_overrides();
        assert_eq!(after.len(), MAX_CHART_OVERRIDES);
        assert!(!after.contains_key("z-first"));
        assert!(after.contains_key("chart-0000"));
        assert_eq!(after.get("chart-new").and_then(|p| p.animate), Some(false));

        // Refreshing an existing chart must not grow the map or evict it.
        set_chart_override(
            "chart-0000".to_string(),
            ChartOverride {
                show_legend: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(all_chart_overrides().len(), MAX_CHART_OVERRIDES);
        assert_eq!(
            get_chart_override("chart-0000").and_then(|p| p.show_legend),
            Some(true)
        );
        clear_chart_override(None);
    }

    #[test]
    fn live_chart_registry_handles_zero_capacity_and_sequence_compaction() {
        let mut reg = LiveChartsRegistry::default();

        // Zero capacity clears existing entries and does not insert.
        reg.upsert(sample_snapshot("a"), 2);
        reg.upsert(sample_snapshot("b"), 0);
        assert!(reg.entries.is_empty());
        assert_eq!(reg.next_seq, 0);

        // Force sequence counter to u64::MAX and verify compaction preserves recency order
        // so the oldest entry ("z-oldest") is evicted instead of the newly inserted entry ("a-newest").
        reg.upsert(sample_snapshot("z-oldest"), 2);
        reg.upsert(sample_snapshot("m-newer"), 2);
        reg.entries.get_mut("z-oldest").expect("z-oldest").seq = u64::MAX - 1;
        reg.entries.get_mut("m-newer").expect("m-newer").seq = u64::MAX;
        reg.next_seq = u64::MAX;

        reg.upsert(sample_snapshot("a-newest"), 2);
        assert_eq!(reg.entries.len(), 2);
        assert!(!reg.entries.contains_key("z-oldest"));
        assert!(reg.entries.contains_key("m-newer"));
        assert!(reg.entries.contains_key("a-newest"));
        assert!(reg.entries["m-newer"].seq < reg.entries["a-newest"].seq);
    }

    #[test]
    fn chart_debug_active_refcount_saturates_and_recovers_poisoned_stores() {
        let _guard = ChartDebugTestGuard::lock();
        assert!(!is_chart_debug_active());

        // Saturating decrement at zero must never underflow into active.
        decrement_active_chart_debug();
        assert!(!is_chart_debug_active());

        increment_active_chart_debug();
        assert!(is_chart_debug_active());
        increment_active_chart_debug();
        assert!(is_chart_debug_active());

        decrement_active_chart_debug();
        assert!(is_chart_debug_active());
        decrement_active_chart_debug();
        assert!(!is_chart_debug_active());

        set_chart_debug_active(true);
        assert!(is_chart_debug_active());
        increment_active_chart_debug();
        set_chart_debug_active(false);
        assert!(!is_chart_debug_active());
        reset_chart_debug_active();
        assert!(is_chart_debug_active());
        decrement_active_chart_debug();
        assert!(!is_chart_debug_active());

        // Poison both global RwLocks on a worker thread and verify all operations recover cleanly.
        assert!(!overrides_store().is_poisoned());
        assert!(!live_charts_store().is_poisoned());
        let poisoned = std::thread::spawn(|| {
            let _ov = overrides_store().write().unwrap_or_else(|e| e.into_inner());
            let _live = live_charts_store()
                .write()
                .unwrap_or_else(|e| e.into_inner());
            panic!("simulated panic holding chart_debug locks");
        })
        .join();
        assert!(poisoned.is_err());
        assert!(overrides_store().is_poisoned());
        assert!(live_charts_store().is_poisoned());

        set_chart_override(
            "u:7".to_string(),
            ChartOverride {
                smooth: Some(false),
                ..Default::default()
            },
        );
        assert_eq!(
            get_chart_override("u:7").and_then(|ov| ov.smooth),
            Some(false)
        );
        report_live_chart(sample_snapshot("u:7"));
        assert_eq!(live_charts().len(), 1);
        assert!(remove_live_chart("u:7"));
        clear_chart_override(None);
        assert!(all_chart_overrides().is_empty());
    }
}
