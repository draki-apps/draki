//! Engine-agnostic interactive state machine for charts: entrance & data-update animations,
//! interactive legend visibility toggling, cursor hover, zoom/pan, and DevTools reporting.

use draki_runtime::chart_debug::LiveChartSnapshot;

use crate::scene::{ChartScene, Point, Size};
use crate::spec::{ChartClickEvent, ChartSpec, build_live_chart_snapshot};

pub const CHART_ENTRANCE_DURATION_SECS: f32 = 0.65;
pub const CHART_DATA_TRANSITION_SECS: f32 = 0.35;
const MIN_ZOOM_SPAN: f32 = 0.08;

/// Result of handling a primary pointer down event on a chart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointerDownOutcome {
    pub needs_redraw: bool,
    pub clicked_point: Option<ChartClickEvent>,
}

/// Persistent per-chart runtime state owned by the host GUI element (Iced Canvas / GPUI Element).
#[derive(Debug, Clone)]
pub struct ChartState {
    pub elapsed: f32,
    pub last_replay_epoch: u64,
    pub cursor: Option<Point>,
    pub was_hovered: bool,
    pub hidden_series: Vec<bool>,
    pub zoom_start: f32,
    pub zoom_end: f32,
    pub is_panning: bool,
    pan_anchor_x: f32,
    pan_start_range: (f32, f32),
    prev_values: Vec<Vec<f32>>,
    target_values: Vec<Vec<f32>>,
    data_anim_elapsed: f32,
    data_initialized: bool,
    pub last_reported_snapshot: Option<LiveChartSnapshot>,
}

impl Default for ChartState {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            cursor: None,
            was_hovered: false,
            hidden_series: Vec::new(),
            zoom_start: 0.0,
            zoom_end: 1.0,
            is_panning: false,
            pan_anchor_x: 0.0,
            pan_start_range: (0.0, 1.0),
            prev_values: Vec::new(),
            target_values: Vec::new(),
            data_anim_elapsed: CHART_DATA_TRANSITION_SECS,
            data_initialized: false,
            last_reported_snapshot: None,
        }
    }
}

impl ChartState {
    /// Synchronizes incoming `spec` series data into state, triggering a smooth transition
    /// whenever values change after initial mount. Returns `true` if a transition started.
    pub fn sync_spec(&mut self, spec: &ChartSpec) -> bool {
        if self.hidden_series.len() != spec.series.len() {
            self.hidden_series.resize(spec.series.len(), false);
        }
        let incoming: Vec<Vec<f32>> = spec.series.iter().map(|s| s.values.clone()).collect();
        if !self.data_initialized {
            self.prev_values = incoming.clone();
            self.target_values = incoming;
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
            self.data_initialized = true;
            return false;
        }
        if series_values_eq(&incoming, &self.target_values) {
            return false;
        }
        // Snapshot currently rendered values (prev -> previous target) before retargeting.
        let current = self.blend_internal(spec.animate);
        self.prev_values = current;
        self.target_values = incoming;
        if spec.animate {
            self.data_anim_elapsed = 0.0;
            true
        } else {
            self.prev_values = self.target_values.clone();
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
            false
        }
    }

    /// Advances entrance and data-transition clocks by `dt_secs`.
    /// Returns `true` while animation frames should continue to be requested.
    pub fn tick(&mut self, animate: bool, dt_secs: f32) -> bool {
        let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
        if replay_epoch != self.last_replay_epoch {
            self.last_replay_epoch = replay_epoch;
            self.elapsed = 0.0;
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
            let scrubbed = draki_runtime::anim_debug::anim_scrub_secs();
            let paused = draki_runtime::anim_debug::is_anim_paused();
            return animate && !paused && scrubbed.is_none();
        }

        if draki_runtime::anim_debug::anim_scrub_secs().is_some() {
            return false;
        }

        if !animate || draki_runtime::anim_debug::is_anim_paused() {
            return false;
        }

        let scale = draki_runtime::anim_debug::anim_time_scale();
        let step = dt_secs.max(0.0) * scale;
        if self.elapsed < CHART_ENTRANCE_DURATION_SECS {
            self.elapsed = (self.elapsed + step).min(CHART_ENTRANCE_DURATION_SECS);
        }
        if self.data_anim_elapsed < CHART_DATA_TRANSITION_SECS {
            self.data_anim_elapsed = (self.data_anim_elapsed + step).min(CHART_DATA_TRANSITION_SECS);
        }

        self.is_animating(animate)
    }

    #[inline]
    pub fn is_animating(&self, animate: bool) -> bool {
        if !animate
            || draki_runtime::anim_debug::is_anim_paused()
            || draki_runtime::anim_debug::anim_scrub_secs().is_some()
        {
            return false;
        }
        self.elapsed < CHART_ENTRANCE_DURATION_SECS
            || self.data_anim_elapsed < CHART_DATA_TRANSITION_SECS
    }

    /// Cubic ease-out entrance progress in `[0.0, 1.0]`, respecting `anim_debug` scrubbing.
    #[inline]
    pub fn entrance_progress(&self, animate: bool) -> f32 {
        if !animate {
            return 1.0;
        }
        let elapsed = draki_runtime::anim_debug::anim_scrub_secs().unwrap_or(self.elapsed);
        let t = (elapsed / CHART_ENTRANCE_DURATION_SECS).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// Cubic ease-out data update transition progress in `[0.0, 1.0]`.
    #[inline]
    pub fn data_progress(&self, animate: bool) -> f32 {
        if !animate || self.data_anim_elapsed >= CHART_DATA_TRANSITION_SECS {
            return 1.0;
        }
        let t = (self.data_anim_elapsed / CHART_DATA_TRANSITION_SECS).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    fn blend_internal(&self, animate: bool) -> Vec<Vec<f32>> {
        let p = self.data_progress(animate);
        if p >= 0.999 {
            return self.target_values.clone();
        }
        self.target_values
            .iter()
            .enumerate()
            .map(|(si, target_series)| {
                let prev = self.prev_values.get(si);
                target_series
                    .iter()
                    .enumerate()
                    .map(|(pi, &target)| {
                        if !target.is_finite() {
                            return target;
                        }
                        let from = prev
                            .and_then(|v| v.get(pi).copied())
                            .filter(|v| v.is_finite())
                            .unwrap_or(0.0);
                        from + (target - from) * p
                    })
                    .collect()
            })
            .collect()
    }

    /// Returns interpolated series values blending `prev_values -> spec.series[i].values`.
    pub fn interpolated_values(&self, spec: &ChartSpec) -> Vec<Vec<f32>> {
        let p = self.data_progress(spec.animate);
        if p >= 0.999 || !self.data_initialized {
            return spec.series.iter().map(|s| s.values.clone()).collect();
        }
        spec.series
            .iter()
            .enumerate()
            .map(|(si, s)| {
                let prev = self.prev_values.get(si);
                s.values
                    .iter()
                    .enumerate()
                    .map(|(pi, &target)| {
                        if !target.is_finite() {
                            return target;
                        }
                        let from = prev
                            .and_then(|v| v.get(pi).copied())
                            .filter(|v| v.is_finite())
                            .unwrap_or(0.0);
                        from + (target - from) * p
                    })
                    .collect()
            })
            .collect()
    }

    #[inline]
    pub fn is_series_hidden(&self, series_index: usize) -> bool {
        self.hidden_series.get(series_index).copied().unwrap_or(false)
    }

    pub fn toggle_series(&mut self, series_index: usize) {
        if series_index >= self.hidden_series.len() {
            self.hidden_series.resize(series_index + 1, false);
        }
        self.hidden_series[series_index] = !self.hidden_series[series_index];
    }

    #[inline]
    pub fn is_zoomed(&self) -> bool {
        self.zoom_start > 0.002 || self.zoom_end < 0.998
    }

    pub fn reset_zoom(&mut self) -> bool {
        if !self.is_zoomed() {
            return false;
        }
        self.zoom_start = 0.0;
        self.zoom_end = 1.0;
        self.is_panning = false;
        true
    }

    /// Handles pointer movement (or exit when `pos` is `None`). Returns `true` if redraw is needed.
    pub fn on_pointer_move(&mut self, pos: Option<Point>, size: Size, spec: &ChartSpec) -> bool {
        self.cursor = pos;
        let is_over = pos.is_some();

        if self.is_panning
            && spec.zoomable
            && let Some(pt) = pos
        {
            let span = (self.pan_start_range.1 - self.pan_start_range.0).clamp(MIN_ZOOM_SPAN, 1.0);
            let width = size.width.max(40.0);
            let dx_frac = (pt.x - self.pan_anchor_x) / width * span;
            let mut next_start = self.pan_start_range.0 - dx_frac;
            next_start = next_start.clamp(0.0, 1.0 - span);
            self.zoom_start = next_start;
            self.zoom_end = next_start + span;
            self.was_hovered = true;
            return true;
        }

        let interactive = spec.show_tooltip || (spec.show_legend && spec.interactive_legend);
        if interactive && (is_over || self.was_hovered) {
            self.was_hovered = is_over;
            return true;
        }
        self.was_hovered = is_over;
        false
    }

    /// Handles left mouse button press: checks reset-zoom pill, legend toggle, double-click zoom
    /// reset, pan start, and datum click hit-testing.
    pub fn on_pointer_down(
        &mut self,
        pos: Point,
        scene: &ChartScene,
        spec: &ChartSpec,
        click_count: u8,
    ) -> PointerDownOutcome {
        if let Some(reset_rect) = scene.reset_zoom_rect
            && reset_rect.contains(pos)
            && self.reset_zoom()
        {
            return PointerDownOutcome {
                needs_redraw: true,
                clicked_point: None,
            };
        }

        if spec.show_legend && spec.interactive_legend {
            for hit in &scene.legend_hits {
                if hit.rect.contains(pos) {
                    self.toggle_series(hit.series_index);
                    return PointerDownOutcome {
                        needs_redraw: true,
                        clicked_point: None,
                    };
                }
            }
        }

        if spec.zoomable && click_count >= 2 && self.reset_zoom() {
            return PointerDownOutcome {
                needs_redraw: true,
                clicked_point: None,
            };
        }

        if spec.zoomable
            && self.is_zoomed()
            && scene.plot_rect.is_some_and(|r| r.contains(pos))
        {
            self.is_panning = true;
            self.pan_anchor_x = pos.x;
            self.pan_start_range = (self.zoom_start, self.zoom_end);
        }

        if let Some(clicked) = scene.hovered_click.clone() {
            return PointerDownOutcome {
                needs_redraw: true,
                clicked_point: Some(clicked),
            };
        }

        PointerDownOutcome::default()
    }

    /// Ends any active drag-pan operation.
    pub fn on_pointer_up(&mut self) -> bool {
        if self.is_panning {
            self.is_panning = false;
            return true;
        }
        false
    }

    /// Handles scroll-wheel zoom centered on `pos.x` when `spec.zoomable` is enabled.
    /// Positive `delta_y` zooms in; negative zooms out.
    pub fn on_scroll(&mut self, pos: Point, delta_y: f32, size: Size, spec: &ChartSpec) -> bool {
        if !spec.zoomable || delta_y.abs() < 1e-4 {
            return false;
        }
        let anchor = (pos.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let cur_span = (self.zoom_end - self.zoom_start).clamp(MIN_ZOOM_SPAN, 1.0);
        let factor = if delta_y > 0.0 { 0.85 } else { 1.18 };
        let next_span = (cur_span * factor).clamp(MIN_ZOOM_SPAN, 1.0);
        if (next_span - cur_span).abs() < 1e-4 {
            return false;
        }
        let domain_anchor = self.zoom_start + cur_span * anchor;
        let mut next_start = domain_anchor - next_span * anchor;
        next_start = next_start.clamp(0.0, 1.0 - next_span);
        self.zoom_start = next_start;
        self.zoom_end = (next_start + next_span).min(1.0);
        true
    }

    /// Reports live series snapshot to `draki_runtime::chart_debug` when changed.
    pub fn report_devtools_if_changed(&mut self, chart_id: &str, spec: &ChartSpec, is_dark: bool) {
        let snapshot = build_live_chart_snapshot(chart_id, spec, is_dark);
        if self.last_reported_snapshot.as_ref() != Some(&snapshot) {
            draki_runtime::chart_debug::report_live_chart(snapshot.clone());
            self.last_reported_snapshot = Some(snapshot);
        }
    }
}

fn series_values_eq(a: &[Vec<f32>], b: &[Vec<f32>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b.iter()).all(|(sa, sb)| {
            sa.len() == sb.len()
                && sa
                    .iter()
                    .zip(sb.iter())
                    .all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y)
        })
}
