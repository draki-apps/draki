//! Engine-agnostic chart specification, series definitions, axes, annotations, and formatting.

use std::borrow::Cow;
use std::fmt::Write as _;

use draki_runtime::chart_debug::{ChartOverride, LiveChartSeries, LiveChartSnapshot};

/// RGBA color in linear `[0.0, 1.0]` channel floats, independent of any GUI crate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ChartColor {
    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    #[inline]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    #[inline]
    pub fn from_rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: 1.0,
        }
    }

    #[inline]
    pub fn from_rgba8(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: finite_unit(a, 1.0),
        }
    }

    #[inline]
    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: finite_unit(a, 1.0),
            ..self
        }
    }

    #[inline]
    pub fn scale_alpha(self, factor: f32) -> Self {
        let a = if self.a.is_finite() && factor.is_finite() {
            (self.a * factor).clamp(0.0, 1.0)
        } else {
            finite_unit(self.a, 1.0)
        };
        Self { a, ..self }
    }

    pub fn to_hex(self) -> String {
        let mut buf = [0u8; 9];
        let len = self.write_hex_bytes(&mut buf);
        std::str::from_utf8(&buf[..len])
            .unwrap_or("#000000")
            .to_string()
    }

    /// Formats this color as lowercase `#rrggbb` or `#rrggbbaa` into `buf` without heap allocation.
    #[inline]
    pub(crate) fn write_hex_bytes(self, buf: &mut [u8; 9]) -> usize {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let r = (finite_unit(self.r, 0.0) * 255.0).round() as u8;
        let g = (finite_unit(self.g, 0.0) * 255.0).round() as u8;
        let b = (finite_unit(self.b, 0.0) * 255.0).round() as u8;
        let a = finite_unit(self.a, 1.0);
        buf[0] = b'#';
        buf[1] = HEX[(r >> 4) as usize];
        buf[2] = HEX[(r & 0x0f) as usize];
        buf[3] = HEX[(g >> 4) as usize];
        buf[4] = HEX[(g & 0x0f) as usize];
        buf[5] = HEX[(b >> 4) as usize];
        buf[6] = HEX[(b & 0x0f) as usize];
        if a < 0.999 {
            let a = (a * 255.0).round() as u8;
            buf[7] = HEX[(a >> 4) as usize];
            buf[8] = HEX[(a & 0x0f) as usize];
            9
        } else {
            7
        }
    }

    /// Zero-allocation equality check against a hex string produced by [`Self::to_hex`].
    #[inline]
    pub(crate) fn matches_hex(self, hex: &str) -> bool {
        let mut buf = [0u8; 9];
        let len = self.write_hex_bytes(&mut buf);
        hex.as_bytes() == &buf[..len]
    }

    pub fn to_css_rgba(self) -> String {
        let r = (finite_unit(self.r, 0.0) * 255.0).round() as u8;
        let g = (finite_unit(self.g, 0.0) * 255.0).round() as u8;
        let b = (finite_unit(self.b, 0.0) * 255.0).round() as u8;
        let a = finite_unit(self.a, 1.0);
        if a < 0.999 {
            format!("rgba({r},{g},{b},{a:.3})")
        } else {
            format!("rgb({r},{g},{b})")
        }
    }
}

#[inline]
fn finite_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

/// Built-in 8-color accessible light-mode palette.
pub fn default_light_palette() -> [ChartColor; 8] {
    [
        ChartColor::from_rgb8(99, 102, 241), // indigo
        ChartColor::from_rgb8(16, 185, 129), // emerald
        ChartColor::from_rgb8(245, 158, 11), // amber
        ChartColor::from_rgb8(244, 63, 94),  // rose
        ChartColor::from_rgb8(14, 165, 233), // sky
        ChartColor::from_rgb8(139, 92, 246), // violet
        ChartColor::from_rgb8(20, 184, 166), // teal
        ChartColor::from_rgb8(249, 115, 22), // orange
    ]
}

/// Built-in 8-color accessible dark-mode palette.
pub fn default_dark_palette() -> [ChartColor; 8] {
    [
        ChartColor::from_rgb8(129, 140, 248), // indigo-400
        ChartColor::from_rgb8(52, 211, 153),  // emerald-400
        ChartColor::from_rgb8(251, 191, 36),  // amber-400
        ChartColor::from_rgb8(251, 113, 133), // rose-400
        ChartColor::from_rgb8(56, 189, 248),  // sky-400
        ChartColor::from_rgb8(167, 139, 250), // violet-400
        ChartColor::from_rgb8(45, 212, 191),  // teal-400
        ChartColor::from_rgb8(251, 146, 60),  // orange-400
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKind {
    Line,
    Area,
    Bar,
    Donut,
    Scatter,
    Radar,
    Combo,
    Radial,
    Sparkline,
}

impl ChartKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Area => "area",
            Self::Bar => "bar",
            Self::Donut => "donut",
            Self::Scatter => "scatter",
            Self::Radar => "radar",
            Self::Combo => "combo",
            Self::Radial => "radial",
            Self::Sparkline => "sparkline",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeriesKind {
    #[default]
    Auto,
    Line,
    Area,
    Bar,
    Scatter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CurveMode {
    Linear,
    #[default]
    Smooth,
    StepAfter,
    StepBefore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StackingMode {
    #[default]
    None,
    Stacked,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisScale {
    #[default]
    Linear,
    Log,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AxisSide {
    #[default]
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LegendPosition {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValueNotation {
    #[default]
    Auto,
    Compact,
    Fixed,
    Percent,
}

/// Compile-time serializable numeric formatter (zero JS runtime callbacks required).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ValueFormat {
    pub notation: ValueNotation,
    pub decimals: Option<u8>,
    pub prefix: String,
    pub suffix: String,
}

impl ValueFormat {
    /// Formats `val` directly into `out` without allocating an intermediate `String`.
    pub fn format_into(&self, out: &mut String, val: f32) {
        if !val.is_finite() {
            out.push('—');
            return;
        }
        let abs = val.abs();
        let effective_decimals: u8 = match self.notation {
            ValueNotation::Percent => self.decimals.unwrap_or(0).min(12),
            ValueNotation::Fixed => self.decimals.unwrap_or(1).min(12),
            ValueNotation::Compact | ValueNotation::Auto => {
                if abs >= 1_000.0 {
                    self.decimals.unwrap_or(1).min(12)
                } else if let Some(dec) = self.decimals {
                    dec.min(12)
                } else if abs.fract() < 0.05 {
                    0
                } else {
                    1
                }
            }
        };
        let zero_cutoff = 0.5_f64 * 10.0_f64.powi(-i32::from(effective_decimals));
        let is_neg = val < 0.0 && f64::from(abs) >= zero_cutoff.max(1e-9);
        if is_neg {
            out.push('-');
        }
        if !self.prefix.is_empty() {
            out.push_str(&self.prefix);
        }
        let d = usize::from(effective_decimals);
        match self.notation {
            ValueNotation::Percent => {
                let _ = write!(out, "{abs:.d$}%");
            }
            ValueNotation::Fixed => {
                let _ = write!(out, "{abs:.d$}");
            }
            ValueNotation::Compact | ValueNotation::Auto => {
                if abs >= 1_000_000_000.0 {
                    let _ = write!(out, "{:.*}B", d, abs / 1_000_000_000.0);
                } else if abs >= 1_000_000.0 {
                    let _ = write!(out, "{:.*}M", d, abs / 1_000_000.0);
                } else if abs >= 1_000.0 {
                    let _ = write!(out, "{:.*}k", d, abs / 1_000.0);
                } else {
                    let _ = write!(out, "{abs:.d$}");
                }
            }
        }
        if !self.suffix.is_empty() {
            out.push_str(&self.suffix);
        }
    }

    pub fn format(&self, v: f32) -> String {
        let mut out = String::with_capacity(self.prefix.len() + self.suffix.len() + 12);
        self.format_into(&mut out, v);
        out
    }
}

/// Configuration for an X, primary Y, or secondary right Y axis.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisSpec {
    pub show: bool,
    pub title: Option<String>,
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub scale: AxisScale,
    pub tick_count: u8,
    pub show_grid: bool,
    pub format: ValueFormat,
}

impl Default for AxisSpec {
    fn default() -> Self {
        Self {
            show: true,
            title: None,
            min: None,
            max: None,
            scale: AxisScale::Linear,
            tick_count: 5,
            show_grid: true,
            format: ValueFormat::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RefAxis {
    #[default]
    Y,
    YRight,
    X,
}

/// Static horizontal or vertical reference threshold line.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceLine {
    pub value: f32,
    pub axis: RefAxis,
    pub label: Option<String>,
    pub color: ChartColor,
    pub dark_color: ChartColor,
    pub dashed: bool,
}

/// Shaded threshold interval band across the plot area.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceBand {
    pub from: f32,
    pub to: f32,
    pub axis: RefAxis,
    pub label: Option<String>,
    pub color: ChartColor,
    pub dark_color: ChartColor,
}

/// A single data series inside a [`ChartSpec`].
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    pub label: String,
    pub values: Vec<f32>,
    pub x_values: Vec<f32>,
    pub size_values: Vec<f32>,
    pub color: ChartColor,
    pub dark_color: ChartColor,
    pub kind: SeriesKind,
    pub y_axis: AxisSide,
    pub fill_area: bool,
    pub stroke_width: f32,
    pub dashed: bool,
    pub show_points: bool,
    pub point_radius: f32,
    pub curve: Option<CurveMode>,
}

impl Default for ChartSeries {
    fn default() -> Self {
        Self {
            label: String::new(),
            values: Vec::new(),
            x_values: Vec::new(),
            size_values: Vec::new(),
            color: default_light_palette()[0],
            dark_color: default_dark_palette()[0],
            kind: SeriesKind::Auto,
            y_axis: AxisSide::Left,
            fill_area: false,
            stroke_width: 2.0,
            dashed: false,
            show_points: false,
            point_radius: 3.5,
            curve: None,
        }
    }
}

impl ChartSeries {
    #[inline]
    pub fn resolved_color(&self, is_dark: bool) -> ChartColor {
        if is_dark { self.dark_color } else { self.color }
    }

    pub fn resolved_kind(&self, chart_kind: ChartKind) -> SeriesKind {
        if self.kind != SeriesKind::Auto {
            return self.kind;
        }
        match chart_kind {
            ChartKind::Bar => SeriesKind::Bar,
            ChartKind::Area => SeriesKind::Area,
            ChartKind::Scatter => SeriesKind::Scatter,
            _ => SeriesKind::Line,
        }
    }
}

/// Full engine-agnostic chart specification.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    pub kind: ChartKind,
    pub labels: Vec<String>,
    pub series: Vec<ChartSeries>,
    pub smooth: bool,
    pub curve: CurveMode,
    pub stacking: StackingMode,
    pub horizontal: bool,
    pub show_grid: bool,
    pub show_axes: bool,
    pub show_legend: bool,
    pub legend_position: LegendPosition,
    pub interactive_legend: bool,
    pub show_tooltip: bool,
    pub show_values: bool,
    pub connect_nulls: bool,
    pub animate: bool,
    pub zoomable: bool,
    pub donut_ratio: f32,
    pub bar_radius: f32,
    pub start_angle_deg: f32,
    pub end_angle_deg: f32,
    pub x_axis: AxisSpec,
    pub y_axis: AxisSpec,
    pub y_axis_right: Option<AxisSpec>,
    pub reference_lines: Vec<ReferenceLine>,
    pub reference_bands: Vec<ReferenceBand>,
    pub empty_text: Option<String>,
}

impl Default for ChartSpec {
    fn default() -> Self {
        Self {
            kind: ChartKind::Line,
            labels: Vec::new(),
            series: Vec::new(),
            smooth: true,
            curve: CurveMode::Smooth,
            stacking: StackingMode::None,
            horizontal: false,
            show_grid: true,
            show_axes: true,
            show_legend: false,
            legend_position: LegendPosition::Top,
            interactive_legend: true,
            show_tooltip: true,
            show_values: false,
            connect_nulls: false,
            animate: true,
            zoomable: false,
            donut_ratio: 0.62,
            bar_radius: 4.0,
            start_angle_deg: -90.0,
            end_angle_deg: 270.0,
            x_axis: AxisSpec {
                show_grid: false,
                ..AxisSpec::default()
            },
            y_axis: AxisSpec::default(),
            y_axis_right: None,
            reference_lines: Vec::new(),
            reference_bands: Vec::new(),
            empty_text: None,
        }
    }
}

impl ChartSpec {
    #[inline]
    pub fn effective_curve(&self, series: &ChartSeries) -> CurveMode {
        if let Some(c) = series.curve {
            return c;
        }
        if !self.smooth && self.curve == CurveMode::Smooth {
            CurveMode::Linear
        } else {
            self.curve
        }
    }

    pub fn has_right_axis(&self) -> bool {
        self.y_axis_right.is_some()
            || self.series.iter().any(|s| s.y_axis == AxisSide::Right)
            || self
                .reference_lines
                .iter()
                .any(|r| r.axis == RefAxis::YRight)
            || self
                .reference_bands
                .iter()
                .any(|r| r.axis == RefAxis::YRight)
    }

    pub fn effective_right_axis(&self) -> AxisSpec {
        self.y_axis_right.clone().unwrap_or_else(|| AxisSpec {
            show_grid: false,
            ..AxisSpec::default()
        })
    }

    /// Borrowing variant of [`Self::effective_right_axis`] that avoids cloning `AxisSpec`.
    pub fn effective_right_axis_ref(&self) -> Cow<'_, AxisSpec> {
        static DEFAULT_RIGHT_AXIS: AxisSpec = AxisSpec {
            show: true,
            title: None,
            min: None,
            max: None,
            scale: AxisScale::Linear,
            tick_count: 5,
            show_grid: false,
            format: ValueFormat {
                notation: ValueNotation::Auto,
                decimals: None,
                prefix: String::new(),
                suffix: String::new(),
            },
        };
        Cow::Borrowed(self.y_axis_right.as_ref().unwrap_or(&DEFAULT_RIGHT_AXIS))
    }
}

/// Payload produced when the user clicks a chart datum (point, bar, or slice).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartClickEvent {
    pub series_index: usize,
    pub series_label: String,
    pub point_index: usize,
    pub label: String,
    pub value: f32,
}

fn apply_chart_override_in_place(out: &mut ChartSpec, ov: &ChartOverride) {
    if let Some(v) = ov.show_grid {
        out.show_grid = v;
        out.y_axis.show_grid = v;
    }
    if let Some(v) = ov.show_axes {
        out.show_axes = v;
        out.x_axis.show = v;
        out.y_axis.show = v;
    }
    if let Some(v) = ov.show_legend {
        out.show_legend = v;
    }
    if let Some(v) = ov.show_tooltip {
        out.show_tooltip = v;
    }
    if let Some(v) = ov.smooth {
        out.smooth = v;
        out.curve = if v {
            CurveMode::Smooth
        } else {
            CurveMode::Linear
        };
    }
    if let Some(v) = ov.animate {
        out.animate = v;
    }
}

/// Applies a single [`ChartOverride`] patch from DevTools onto `spec`.
pub fn apply_chart_override(spec: &ChartSpec, ov: &ChartOverride) -> ChartSpec {
    let mut out = spec.clone();
    apply_chart_override_in_place(&mut out, ov);
    out
}

/// Resolves the effective chart spec after applying `"__global__"` and per-chart DevTools overrides.
pub fn effective_chart_spec(spec: &ChartSpec, chart_id: Option<&str>) -> ChartSpec {
    effective_chart_spec_cow(spec, chart_id).into_owned()
}

/// Allocation-free `Cow` variant of [`effective_chart_spec`] when no overrides are active.
pub fn effective_chart_spec_cow<'a>(
    spec: &'a ChartSpec,
    chart_id: Option<&str>,
) -> Cow<'a, ChartSpec> {
    let global_ov = draki_runtime::chart_debug::get_chart_override("__global__");
    let specific_ov = chart_id.and_then(draki_runtime::chart_debug::get_chart_override);
    if global_ov.is_none() && specific_ov.is_none() {
        return Cow::Borrowed(spec);
    }
    let mut out = spec.clone();
    if let Some(ov) = global_ov {
        apply_chart_override_in_place(&mut out, &ov);
    }
    if let Some(ov) = specific_ov {
        apply_chart_override_in_place(&mut out, &ov);
    }
    Cow::Owned(out)
}

/// Zero-allocation check whether an existing [`LiveChartSnapshot`] already reflects
/// `(chart_id, spec, is_dark)`.
pub fn snapshot_matches_spec(
    snap: &LiveChartSnapshot,
    chart_id: &str,
    spec: &ChartSpec,
    is_dark: bool,
) -> bool {
    if snap.chart_id != chart_id
        || snap.chart_type != spec.kind.as_str()
        || snap.smooth != spec.smooth
        || snap.show_grid != spec.show_grid
        || snap.show_axes != spec.show_axes
        || snap.show_legend != spec.show_legend
        || snap.show_tooltip != spec.show_tooltip
        || snap.animate != spec.animate
        || snap.labels != spec.labels
        || snap.series.len() != spec.series.len()
    {
        return false;
    }
    snap.series.iter().zip(spec.series.iter()).all(|(live, s)| {
        live.label == s.label
            && s.resolved_color(is_dark).matches_hex(&live.color)
            && live.values == s.values
    })
}

/// Builds a serializable [`LiveChartSnapshot`] with series statistics for DevTools inspection.
pub fn build_live_chart_snapshot(
    chart_id: &str,
    spec: &ChartSpec,
    is_dark: bool,
) -> LiveChartSnapshot {
    let series = spec
        .series
        .iter()
        .map(|s| {
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            let mut sum = 0.0_f64;
            let mut count = 0usize;
            for &v in &s.values {
                if v.is_finite() {
                    if v < min {
                        min = v;
                    }
                    if v > max {
                        max = v;
                    }
                    sum += f64::from(v);
                    count += 1;
                }
            }
            let (min, max, avg, sum) = if count == 0 {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                let avg = (sum / count as f64) as f32;
                let sum_f = sum as f32;
                (
                    min,
                    max,
                    if avg.is_finite() { avg } else { 0.0 },
                    if sum_f.is_finite() {
                        sum_f
                    } else {
                        f32::MAX.copysign(sum as f32)
                    },
                )
            };
            LiveChartSeries {
                label: s.label.clone(),
                color: s.resolved_color(is_dark).to_hex(),
                values: s.values.clone(),
                min,
                max,
                avg,
                sum,
            }
        })
        .collect();

    LiveChartSnapshot {
        chart_id: chart_id.to_string(),
        chart_type: spec.kind.as_str().to_string(),
        labels: spec.labels.clone(),
        series,
        smooth: spec.smooth,
        show_grid: spec.show_grid,
        show_axes: spec.show_axes,
        show_legend: spec.show_legend,
        show_tooltip: spec.show_tooltip,
        animate: spec.animate,
    }
}
