//! Shared lightweight chart debug registry decoupling UI chart renderers from DevTools.

use std::collections::BTreeMap;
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

fn overrides_store() -> &'static RwLock<BTreeMap<String, ChartOverride>> {
    static STORE: OnceLock<RwLock<BTreeMap<String, ChartOverride>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(BTreeMap::new()))
}

fn live_charts_store() -> &'static RwLock<BTreeMap<String, LiveChartSnapshot>> {
    static STORE: OnceLock<RwLock<BTreeMap<String, LiveChartSnapshot>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(BTreeMap::new()))
}

pub fn set_chart_override(chart_id: String, patch: ChartOverride) {
    let mut map = overrides_store().write().unwrap_or_else(|e| e.into_inner());
    let entry = map.entry(chart_id).or_default();
    entry.merge_from(patch);
}

pub fn clear_chart_override(chart_id: Option<&str>) {
    let mut map = overrides_store().write().unwrap_or_else(|e| e.into_inner());
    match chart_id {
        Some(id) => {
            map.remove(id);
        }
        None => {
            map.clear();
        }
    }
}

pub fn get_chart_override(chart_id: &str) -> Option<ChartOverride> {
    let map = overrides_store().read().unwrap_or_else(|e| e.into_inner());
    map.get(chart_id).cloned()
}

pub fn all_chart_overrides() -> BTreeMap<String, ChartOverride> {
    let map = overrides_store().read().unwrap_or_else(|e| e.into_inner());
    map.clone()
}

pub fn report_live_chart(snapshot: LiveChartSnapshot) {
    let mut map = live_charts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    map.insert(snapshot.chart_id.clone(), snapshot);
}

pub fn live_charts() -> Vec<LiveChartSnapshot> {
    let map = live_charts_store()
        .read()
        .unwrap_or_else(|e| e.into_inner());
    map.values().cloned().collect()
}

pub fn clear_live_charts() {
    let mut map = live_charts_store()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    map.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static CHART_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn chart_overrides_merge_and_clear() {
        let _guard = CHART_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_chart_override(None);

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
    fn live_chart_reporting_upserts_and_clears() {
        let _guard = CHART_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_live_charts();

        let snap = LiveChartSnapshot {
            chart_id: "chart-latency".to_string(),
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
        };

        report_live_chart(snap.clone());
        let charts = live_charts();
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0], snap);

        let mut updated = snap;
        updated.smooth = false;
        report_live_chart(updated.clone());
        let charts = live_charts();
        assert_eq!(charts.len(), 1);
        assert!(!charts[0].smooth);

        clear_live_charts();
        assert!(live_charts().is_empty());
    }
}
