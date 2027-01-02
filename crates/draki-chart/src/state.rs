//! Engine-agnostic interactive state machine for charts: entrance & data-update animations,
//! interactive legend visibility toggling, cursor hover, zoom/pan, and DevTools reporting.

use std::borrow::Cow;

use draki_runtime::chart_debug::LiveChartSnapshot;

use crate::scene::{ChartScene, Point, Size};
use crate::spec::{
    ChartClickEvent, ChartKind, ChartSpec, build_live_chart_snapshot, snapshot_matches_spec,
};

pub const CHART_ENTRANCE_DURATION_SECS: f32 = 0.65;
pub const CHART_DATA_TRANSITION_SECS: f32 = 0.35;
const MIN_ZOOM_SPAN: f32 = 0.08;
/// Largest accepted frame delta. Existing transition tests step by up to `0.65s`.
const MAX_CHART_DT: f32 = 1.0;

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
        let slots = hidden_slot_count(spec);
        if self.hidden_series.len() != slots {
            self.hidden_series.resize(slots, false);
        }
        if !self.data_initialized {
            copy_series_values_into(&mut self.prev_values, spec);
            copy_series_values_into(&mut self.target_values, spec);
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
            self.data_initialized = true;
            return false;
        }
        // Compare against the spec slices first so unchanged frames allocate nothing.
        if series_matches_spec(&self.target_values, spec) {
            return false;
        }
        if !spec.animate {
            copy_series_values_into(&mut self.target_values, spec);
            copy_series_values_into(&mut self.prev_values, spec);
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
            return false;
        }
        // Snapshot currently rendered values (prev -> previous target) in place before retargeting.
        self.blend_into_prev(true);
        copy_series_values_into(&mut self.target_values, spec);
        self.data_anim_elapsed = 0.0;
        true
    }

    /// Advances entrance and data-transition clocks by `dt_secs`.
    /// Returns `true` while animation frames should continue to be requested.
    pub fn tick(&mut self, animate: bool, dt_secs: f32) -> bool {
        if !self.elapsed.is_finite() || self.elapsed < 0.0 {
            self.elapsed = 0.0;
        }
        if !self.data_anim_elapsed.is_finite() || self.data_anim_elapsed < 0.0 {
            self.data_anim_elapsed = CHART_DATA_TRANSITION_SECS;
        }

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
        let dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, MAX_CHART_DT)
        } else if dt_secs.is_infinite() && dt_secs.is_sign_positive() {
            MAX_CHART_DT
        } else {
            0.0
        };
        let step = if scale.is_finite() {
            let scaled = dt * scale.max(0.0);
            if scaled.is_finite() { scaled } else { 0.0 }
        } else {
            0.0
        };
        if self.elapsed < CHART_ENTRANCE_DURATION_SECS {
            self.elapsed = (self.elapsed + step).min(CHART_ENTRANCE_DURATION_SECS);
        }
        if self.data_anim_elapsed < CHART_DATA_TRANSITION_SECS {
            self.data_anim_elapsed =
                (self.data_anim_elapsed + step).min(CHART_DATA_TRANSITION_SECS);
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
        (self.elapsed.is_finite() && self.elapsed < CHART_ENTRANCE_DURATION_SECS)
            || (self.data_anim_elapsed.is_finite()
                && self.data_anim_elapsed < CHART_DATA_TRANSITION_SECS)
    }

    /// Cubic ease-out entrance progress in `[0.0, 1.0]`, respecting `anim_debug` scrubbing.
    #[inline]
    pub fn entrance_progress(&self, animate: bool) -> f32 {
        if !animate {
            return 1.0;
        }
        let elapsed = draki_runtime::anim_debug::anim_scrub_secs().unwrap_or(self.elapsed);
        if !elapsed.is_finite() {
            return 1.0;
        }
        let t = (elapsed / CHART_ENTRANCE_DURATION_SECS).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// Cubic ease-out data update transition progress in `[0.0, 1.0]`.
    #[inline]
    pub fn data_progress(&self, animate: bool) -> f32 {
        if !animate
            || !self.data_anim_elapsed.is_finite()
            || self.data_anim_elapsed >= CHART_DATA_TRANSITION_SECS
        {
            return 1.0;
        }
        let t = (self.data_anim_elapsed / CHART_DATA_TRANSITION_SECS).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    /// Returns sanitized `(zoom_start, zoom_end)` inside `[0.0, 1.0]` with minimum span.
    #[inline]
    pub(crate) fn sanitized_zoom_range(&self) -> (f32, f32) {
        if !self.zoom_start.is_finite()
            || !self.zoom_end.is_finite()
            || self.zoom_end <= self.zoom_start
        {
            return (0.0, 1.0);
        }
        let lo = self.zoom_start.clamp(0.0, 1.0 - MIN_ZOOM_SPAN);
        let hi = self.zoom_end.clamp(lo + MIN_ZOOM_SPAN, 1.0);
        (lo, hi)
    }

    fn blend_into_prev(&mut self, animate: bool) {
        let p = self.data_progress(animate);
        if p >= 0.999 {
            copy_nested_slices_into(&mut self.prev_values, &self.target_values);
            return;
        }
        self.prev_values.truncate(self.target_values.len());
        for (si, target_series) in self.target_values.iter().enumerate() {
            if si < self.prev_values.len() {
                let prev_series = &mut self.prev_values[si];
                let overlap = prev_series.len().min(target_series.len());
                for pi in 0..overlap {
                    let target = target_series[pi];
                    if !target.is_finite() {
                        prev_series[pi] = target;
                    } else {
                        let from = if prev_series[pi].is_finite() {
                            prev_series[pi]
                        } else {
                            0.0
                        };
                        prev_series[pi] = from + (target - from) * p;
                    }
                }
                prev_series.truncate(target_series.len());
                if target_series.len() > overlap {
                    prev_series.reserve(target_series.len() - overlap);
                    for &target in &target_series[overlap..] {
                        if !target.is_finite() {
                            prev_series.push(target);
                        } else {
                            prev_series.push(target * p);
                        }
                    }
                }
            } else {
                let mut blended = Vec::with_capacity(target_series.len());
                for &target in target_series {
                    if !target.is_finite() {
                        blended.push(target);
                    } else {
                        blended.push(target * p);
                    }
                }
                self.prev_values.push(blended);
            }
        }
    }

    /// Borrows series values directly when settled, or blends `prev_values -> spec.series[i].values`.
    pub(crate) fn interpolated_values_cow<'a>(&self, spec: &'a ChartSpec) -> Vec<Cow<'a, [f32]>> {
        let p = self.data_progress(spec.animate);
        if p >= 0.999 || !self.data_initialized {
            return spec
                .series
                .iter()
                .map(|s| Cow::Borrowed(s.values.as_slice()))
                .collect();
        }
        spec.series
            .iter()
            .enumerate()
            .map(|(si, s)| {
                let prev = self.prev_values.get(si);
                let mut out = Vec::with_capacity(s.values.len());
                for (pi, &target) in s.values.iter().enumerate() {
                    if !target.is_finite() {
                        out.push(target);
                    } else {
                        let from = prev
                            .and_then(|v| v.get(pi).copied())
                            .filter(|v| v.is_finite())
                            .unwrap_or(0.0);
                        out.push(from + (target - from) * p);
                    }
                }
                Cow::Owned(out)
            })
            .collect()
    }

    /// Returns interpolated series values blending `prev_values -> spec.series[i].values`.
    pub fn interpolated_values(&self, spec: &ChartSpec) -> Vec<Vec<f32>> {
        self.interpolated_values_cow(spec)
            .into_iter()
            .map(Cow::into_owned)
            .collect()
    }

    #[inline]
    pub fn is_series_hidden(&self, series_index: usize) -> bool {
        self.hidden_series
            .get(series_index)
            .copied()
            .unwrap_or(false)
    }

    pub fn toggle_series(&mut self, series_index: usize) {
        if series_index >= self.hidden_series.len() {
            self.hidden_series.resize(series_index + 1, false);
        }
        self.hidden_series[series_index] = !self.hidden_series[series_index];
    }

    #[inline]
    pub fn is_zoomed(&self) -> bool {
        let (lo, hi) = self.sanitized_zoom_range();
        lo > 0.002 || hi < 0.998
    }

    pub fn reset_zoom(&mut self) -> bool {
        let was_invalid = !self.zoom_start.is_finite()
            || !self.zoom_end.is_finite()
            || self.zoom_end <= self.zoom_start;
        if !was_invalid && !self.is_zoomed() {
            return false;
        }
        self.zoom_start = 0.0;
        self.zoom_end = 1.0;
        self.is_panning = false;
        true
    }

    /// Handles pointer movement (or exit when `pos` is `None`). Returns `true` if redraw is needed.
    pub fn on_pointer_move(&mut self, pos: Option<Point>, size: Size, spec: &ChartSpec) -> bool {
        self.recover_zoom();
        // NaN fails every comparison, and `NaN.clamp` returns NaN — drop it before any clamp.
        let pos = pos.filter(|p| p.x.is_finite() && p.y.is_finite());
        self.cursor = pos;
        let is_over = pos.is_some();

        if self.is_panning
            && spec.zoomable
            && let Some(pt) = pos
        {
            if !size.width.is_finite() || !self.pan_anchor_x.is_finite() {
                self.was_hovered = true;
                return true;
            }
            let span = (self.pan_start_range.1 - self.pan_start_range.0).clamp(MIN_ZOOM_SPAN, 1.0);
            let width = if size.width.is_finite() {
                size.width.max(40.0)
            } else {
                40.0
            };
            let dx_frac = (pt.x - self.pan_anchor_x) / width * span;
            if dx_frac.is_finite() && span.is_finite() {
                let next_start =
                    (self.pan_start_range.0 - dx_frac).clamp(0.0, (1.0 - span).max(0.0));
                if next_start.is_finite() {
                    self.zoom_start = next_start;
                    self.zoom_end = (next_start + span).min(1.0);
                }
            }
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
        self.recover_zoom();
        if !pos.x.is_finite() || !pos.y.is_finite() {
            return PointerDownOutcome::default();
        }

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

        if spec.zoomable && self.is_zoomed() && scene.plot_rect.is_some_and(|r| r.contains(pos)) {
            self.is_panning = true;
            self.pan_anchor_x = pos.x;
            self.pan_start_range = self.sanitized_zoom_range();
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
        self.recover_zoom();
        if !spec.zoomable || !delta_y.is_finite() || delta_y.abs() < 1e-4 {
            return false;
        }
        if !pos.x.is_finite()
            || !pos.y.is_finite()
            || !size.width.is_finite()
            || size.width <= 0.0
            || !size.height.is_finite()
            || size.height <= 0.0
        {
            return false;
        }
        let anchor = (pos.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let cur_span = (self.zoom_end - self.zoom_start).clamp(MIN_ZOOM_SPAN, 1.0);
        if !anchor.is_finite() || !cur_span.is_finite() {
            return false;
        }
        let factor = if delta_y > 0.0 { 0.85 } else { 1.18 };
        let next_span = (cur_span * factor).clamp(MIN_ZOOM_SPAN, 1.0);
        if !next_span.is_finite() || (next_span - cur_span).abs() < 1e-4 {
            return false;
        }
        let domain_anchor = self.zoom_start + cur_span * anchor;
        let next_start =
            (domain_anchor - next_span * anchor).clamp(0.0, (1.0 - next_span).max(0.0));
        if !next_start.is_finite() {
            return false;
        }
        self.zoom_start = next_start;
        self.zoom_end = (next_start + next_span).min(1.0);
        true
    }

    fn recover_zoom(&mut self) {
        if !self.zoom_start.is_finite()
            || !self.zoom_end.is_finite()
            || self.zoom_end <= self.zoom_start
        {
            self.zoom_start = 0.0;
            self.zoom_end = 1.0;
            self.pan_start_range = (0.0, 1.0);
            self.is_panning = false;
        }
    }

    /// Returns the elapsed time of the current smooth data transition animation.
    #[inline]
    pub fn data_anim_elapsed(&self) -> f32 {
        self.data_anim_elapsed
    }

    /// Reports live series snapshot to `draki_runtime::chart_debug` when changed.
    pub fn report_devtools_if_changed(&mut self, chart_id: &str, spec: &ChartSpec, is_dark: bool) {
        if self
            .last_reported_snapshot
            .as_ref()
            .is_some_and(|snap| snapshot_matches_spec(snap, chart_id, spec, is_dark))
        {
            return;
        }
        let snapshot = build_live_chart_snapshot(chart_id, spec, is_dark);
        if self.last_reported_snapshot.as_ref() != Some(&snapshot) {
            draki_runtime::chart_debug::report_live_chart(snapshot.clone());
            self.last_reported_snapshot = Some(snapshot);
        }
    }
}

fn copy_series_values_into(dst: &mut Vec<Vec<f32>>, spec: &ChartSpec) {
    dst.truncate(spec.series.len());
    for (i, s) in spec.series.iter().enumerate() {
        if i < dst.len() {
            dst[i].clear();
            dst[i].extend_from_slice(&s.values);
        } else {
            dst.push(s.values.clone());
        }
    }
}

fn copy_nested_slices_into(dst: &mut Vec<Vec<f32>>, src: &[Vec<f32>]) {
    dst.truncate(src.len());
    for (i, s) in src.iter().enumerate() {
        if i < dst.len() {
            dst[i].clear();
            dst[i].extend_from_slice(s);
        } else {
            dst.push(s.clone());
        }
    }
}

fn series_matches_spec(target: &[Vec<f32>], spec: &ChartSpec) -> bool {
    target.len() == spec.series.len()
        && target
            .iter()
            .zip(spec.series.iter())
            .all(|(saved, series)| {
                saved.len() == series.values.len()
                    && saved
                        .iter()
                        .zip(series.values.iter())
                        .all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y)
            })
}

/// Single-series donuts toggle individual slices, so hidden flags outlive `series.len()`.
fn hidden_slot_count(spec: &ChartSpec) -> usize {
    if spec.kind == ChartKind::Donut && spec.series.len() == 1 {
        spec.series[0].values.len().max(1)
    } else {
        spec.series.len()
    }
}
