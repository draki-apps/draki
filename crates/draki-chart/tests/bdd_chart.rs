//! Executable Gherkin BDD runner for `draki-chart` (`@chart-rs` scenarios in
//! `tests/bdd/specs/core_motion_and_chart.feature`).

use std::sync::{Mutex, MutexGuard};

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_chart::{
    AxisScale, AxisSide, AxisSpec, ChartClickEvent, ChartColor, ChartKind, ChartScene, ChartSeries,
    ChartSpec, ChartState, CurveMode, DrawCommand, NumericScale, Point, RefAxis, ReferenceBand,
    ReferenceLine, SeriesKind, Size, StackingMode, ValueFormat, ValueNotation,
    effective_chart_spec, render_chart_scene, scene_to_svg,
};
use draki_runtime::chart_debug::LiveChartSnapshot;

static CHART_DEBUG_LOCK: Mutex<()> = Mutex::new(());

struct ChartDebugGuard {
    _lock: MutexGuard<'static, ()>,
}

impl ChartDebugGuard {
    fn lock() -> Self {
        let lock = CHART_DEBUG_LOCK
            .lock()
            .expect("CHART_DEBUG_LOCK mutex poisoned");
        Self::reset_globals();
        Self { _lock: lock }
    }

    fn reset_globals() {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

impl Drop for ChartDebugGuard {
    fn drop(&mut self) {
        Self::reset_globals();
    }
}

fn base_line_spec() -> ChartSpec {
    ChartSpec {
        kind: ChartKind::Line,
        labels: vec!["Mon".into(), "Tue".into(), "Wed".into(), "Thu".into()],
        series: vec![
            ChartSeries {
                label: "Revenue".into(),
                values: vec![-25.0, 15.0, 45.0, -10.0],
                color: ChartColor::from_rgb8(59, 130, 246),
                dark_color: ChartColor::from_rgb8(96, 165, 250),
                show_points: true,
                ..ChartSeries::default()
            },
            ChartSeries {
                label: "Cost".into(),
                values: vec![10.0, 20.0, f32::NAN, 30.0],
                color: ChartColor::from_rgb8(244, 63, 94),
                dark_color: ChartColor::from_rgb8(251, 113, 133),
                dashed: true,
                ..ChartSeries::default()
            },
        ],
        show_legend: true,
        animate: false,
        ..ChartSpec::default()
    }
}

struct ScaleOutputs {
    neg: NumericScale,
    all_neg: NumericScale,
    forced: NumericScale,
    constant: NumericScale,
    inverted: NumericScale,
    non_finite: NumericScale,
    log: NumericScale,
    log_neg: NumericScale,
}

struct FormatInputs {
    currency: ValueFormat,
    pct: ValueFormat,
    ms: ValueFormat,
}

struct FormatOutputs {
    currency_k: String,
    currency_neg_m: String,
    currency_b: String,
    currency_nan: String,
    currency_inf: String,
    currency_neg_inf: String,
    pct_62_5: String,
    ms_12_345: String,
    ms_neg_zero: String,
}

struct InteractionOutputs {
    legend_hit_count: usize,
    toggle_redraw: bool,
    hidden_after_first_click: bool,
    hidden_after_second_click: bool,
    scroll_zoom_changed: bool,
    zoomed_after_scroll: bool,
    zoom_start_before_pan: f32,
    zoom_end_before_pan: f32,
    panning_during_drag: bool,
    pan_moved: bool,
    zoom_start_after_pan: f32,
    zoom_end_after_pan: f32,
    pointer_up_handled: bool,
    panning_after_up: bool,
    dblclick_redraw: bool,
    zoomed_after_dblclick: bool,
    pill_redraw: bool,
    zoomed_after_pill: bool,
    clicked_event: Option<ChartClickEvent>,
}

struct TransitionDebugOutputs {
    nan_sync_first: bool,
    nan_sync_second: bool,
    half_scale_active: bool,
    half_scale_elapsed: f32,
    normal_scale_active: bool,
    update_sync_triggered: bool,
    mid_tick_active: bool,
    mid_interp_first: f32,
    final_tick_active: bool,
    final_interp_series0: Vec<f32>,
    effective_spec: ChartSpec,
    live_snapshots: Vec<LiveChartSnapshot>,
}

#[derive(Default)]
struct ChartWorld {
    debug_guard: Option<ChartDebugGuard>,
    rendered_all_kinds: Vec<(ChartKind, ChartScene, String)>,
    tiny_empty_commands: bool,
    empty_svg: String,
    scale_outputs: Option<ScaleOutputs>,
    format_inputs: Option<FormatInputs>,
    format_outputs: Option<FormatOutputs>,
    interactive_spec: Option<ChartSpec>,
    interactive_state: ChartState,
    interaction_outputs: Option<InteractionOutputs>,
    transition_spec: Option<ChartSpec>,
    transition_outputs: Option<TransitionDebugOutputs>,
}

impl ChartWorld {
    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "specs for all 9 ChartKinds (Line, Area, Bar, Donut, Scatter, Radar, Combo, Radial, Sparkline) plus empty and tiny viewports" =>
            {
                self.rendered_all_kinds.clear();
            }
            "render_chart_scene and scene_to_svg run for each chart" => {
                let size = Size::new(420.0, 240.0);
                let mut state = ChartState::default();
                state.cursor = Some(Point::new(210.0, 120.0));

                let specs = vec![
                    base_line_spec(),
                    ChartSpec {
                        kind: ChartKind::Area,
                        stacking: StackingMode::Percent,
                        ..base_line_spec()
                    },
                    ChartSpec {
                        kind: ChartKind::Bar,
                        stacking: StackingMode::Stacked,
                        show_values: true,
                        ..base_line_spec()
                    },
                    ChartSpec {
                        kind: ChartKind::Donut,
                        labels: vec!["Docs".into(), "Code".into(), "Tests".into()],
                        series: vec![ChartSeries {
                            label: "Share".into(),
                            values: vec![45.0, 35.0, 20.0],
                            ..ChartSeries::default()
                        }],
                        show_legend: true,
                        show_values: true,
                        animate: false,
                        ..ChartSpec::default()
                    },
                    ChartSpec {
                        kind: ChartKind::Scatter,
                        labels: vec!["A".into(), "B".into(), "C".into()],
                        series: vec![ChartSeries {
                            label: "Perf".into(),
                            x_values: vec![10.0, 40.0, 80.0],
                            values: vec![-5.0, 22.0, 64.0],
                            size_values: vec![10.0, 30.0, 80.0],
                            ..ChartSeries::default()
                        }],
                        show_legend: true,
                        animate: false,
                        ..ChartSpec::default()
                    },
                    ChartSpec {
                        kind: ChartKind::Radar,
                        labels: vec![
                            "Speed".into(),
                            "Memory".into(),
                            "Safety".into(),
                            "DX".into(),
                            "Ecosystem".into(),
                        ],
                        series: vec![ChartSeries {
                            label: "Draki".into(),
                            values: vec![95.0, 92.0, 98.0, 88.0, 75.0],
                            ..ChartSeries::default()
                        }],
                        show_legend: true,
                        animate: false,
                        ..ChartSpec::default()
                    },
                    ChartSpec {
                        kind: ChartKind::Combo,
                        labels: vec!["Q1".into(), "Q2".into(), "Q3".into(), "Q4".into()],
                        series: vec![
                            ChartSeries {
                                label: "Sales".into(),
                                values: vec![120.0, 180.0, 150.0, 220.0],
                                kind: SeriesKind::Bar,
                                y_axis: AxisSide::Left,
                                ..ChartSeries::default()
                            },
                            ChartSeries {
                                label: "Margin".into(),
                                values: vec![18.0, 24.0, 21.0, 29.0],
                                kind: SeriesKind::Line,
                                y_axis: AxisSide::Right,
                                show_points: true,
                                ..ChartSeries::default()
                            },
                        ],
                        y_axis_right: Some(AxisSpec {
                            format: ValueFormat {
                                notation: ValueNotation::Percent,
                                decimals: Some(0),
                                ..ValueFormat::default()
                            },
                            ..AxisSpec::default()
                        }),
                        reference_lines: vec![ReferenceLine {
                            value: 160.0,
                            axis: RefAxis::Y,
                            label: Some("Target & Goal".into()),
                            color: ChartColor::from_rgb8(245, 158, 11),
                            dark_color: ChartColor::from_rgb8(251, 191, 36),
                            dashed: true,
                        }],
                        reference_bands: vec![ReferenceBand {
                            from: 100.0,
                            to: 160.0,
                            axis: RefAxis::Y,
                            label: Some("Goal Band".into()),
                            color: ChartColor::from_rgb8(16, 185, 129),
                            dark_color: ChartColor::from_rgb8(52, 211, 153),
                        }],
                        animate: false,
                        show_legend: true,
                        ..ChartSpec::default()
                    },
                    ChartSpec {
                        kind: ChartKind::Radial,
                        labels: vec!["CPU".into(), "RAM".into()],
                        series: vec![ChartSeries {
                            label: "Usage".into(),
                            values: vec![74.0, 58.0],
                            ..ChartSeries::default()
                        }],
                        show_legend: true,
                        animate: false,
                        ..ChartSpec::default()
                    },
                    ChartSpec {
                        kind: ChartKind::Sparkline,
                        series: vec![ChartSeries {
                            label: "Trend".into(),
                            values: vec![4.0, 8.0, 6.0, 12.0, 9.0, 15.0],
                            fill_area: true,
                            show_points: true,
                            ..ChartSeries::default()
                        }],
                        show_grid: false,
                        show_axes: false,
                        show_legend: false,
                        show_tooltip: false,
                        animate: false,
                        ..ChartSpec::default()
                    },
                ];

                for spec in specs {
                    let scene = render_chart_scene(&spec, &state, size, false);
                    let svg = scene_to_svg(&scene);
                    self.rendered_all_kinds.push((spec.kind, scene, svg));
                }

                let tiny = render_chart_scene(&base_line_spec(), &state, Size::new(2.0, 2.0), false);
                self.tiny_empty_commands = tiny.commands.is_empty();

                let empty_spec = ChartSpec {
                    empty_text: Some("Nothing recorded".into()),
                    ..ChartSpec::default()
                };
                self.empty_svg = scene_to_svg(&render_chart_scene(&empty_spec, &state, size, false));
            }
            "all 9 kinds emit finite geometry and valid SVG 1.1 with escaped annotations, dashed strokes, percent ticks, donut slices, and scatter bubble radii" =>
            {
                assert_eq!(self.rendered_all_kinds.len(), 9);
                for (kind, scene, svg) in &self.rendered_all_kinds {
                    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
                    assert!(
                        !svg.contains("NaN") && !svg.contains("inf"),
                        "{kind:?} non-finite"
                    );
                    let has_geom = scene.commands.iter().any(|c| {
                        matches!(
                            c,
                            DrawCommand::FillPath { .. }
                                | DrawCommand::StrokePath { .. }
                                | DrawCommand::FillCircle { .. }
                        )
                    });
                    assert!(has_geom, "{kind:?} emitted no data geometry");
                }
                assert!(self.rendered_all_kinds[0].2.contains("stroke-dasharray="));
                assert!(self.rendered_all_kinds[1].2.contains(">100%<"));
                let donut_slices = self.rendered_all_kinds[3]
                    .1
                    .commands
                    .iter()
                    .filter(|c| matches!(c, DrawCommand::FillPath { .. }))
                    .count();
                assert_eq!(donut_slices, 3);
                let mut bubble_radii: Vec<f32> = self.rendered_all_kinds[4]
                    .1
                    .commands
                    .iter()
                    .filter_map(|c| match c {
                        DrawCommand::FillCircle { radius, .. } if *radius >= 5.0 => Some(*radius),
                        _ => None,
                    })
                    .collect();
                bubble_radii.sort_by(|a, b| a.total_cmp(b));
                assert!(bubble_radii.len() >= 3);
                assert!(bubble_radii.last().unwrap() > &(bubble_radii[0] + 6.0));
                assert!(self.rendered_all_kinds[6].2.contains("Target &amp; Goal"));
                assert!(self.rendered_all_kinds[6].2.contains("Goal Band"));
            }
            "tiny viewports emit empty commands while empty series render custom empty_text" => {
                assert!(self.tiny_empty_commands);
                assert!(self.empty_svg.contains("Nothing recorded"));
            }
            "linear and logarithmic domain ranges including negative, constant, inverted, forced, and non-finite inputs" =>
            {
                self.scale_outputs = None;
            }
            "NumericScale::from_range computes each scale" => {
                self.scale_outputs = Some(ScaleOutputs {
                    neg: NumericScale::from_range(
                        -42.0,
                        38.0,
                        5,
                        true,
                        AxisScale::Linear,
                        None,
                        None,
                    ),
                    all_neg: NumericScale::from_range(
                        -90.0,
                        -12.0,
                        5,
                        true,
                        AxisScale::Linear,
                        None,
                        None,
                    ),
                    forced: NumericScale::from_range(
                        10.0,
                        20.0,
                        5,
                        false,
                        AxisScale::Linear,
                        Some(-10.0),
                        Some(100.0),
                    ),
                    constant: NumericScale::from_range(
                        5.0,
                        5.0,
                        4,
                        false,
                        AxisScale::Linear,
                        None,
                        None,
                    ),
                    inverted: NumericScale::from_range(
                        80.0,
                        -20.0,
                        4,
                        true,
                        AxisScale::Linear,
                        None,
                        None,
                    ),
                    non_finite: NumericScale::from_range(
                        f32::NAN,
                        f32::INFINITY,
                        4,
                        true,
                        AxisScale::Linear,
                        None,
                        None,
                    ),
                    log: NumericScale::from_range(
                        2.0,
                        850.0,
                        5,
                        false,
                        AxisScale::Log,
                        None,
                        None,
                    ),
                    log_neg: NumericScale::from_range(
                        -5.0,
                        50.0,
                        5,
                        false,
                        AxisScale::Log,
                        None,
                        None,
                    ),
                });
            }
            "bounds, ticks, crosses_zero, baseline, and normalize values satisfy exact mathematical invariants" =>
            {
                let out = self.scale_outputs.as_ref().expect("scales computed");
                assert!(out.neg.min <= -42.0 && out.neg.max >= 38.0 && out.neg.crosses_zero());
                assert!((out.neg.baseline() - 0.0).abs() < 1e-5);
                assert!(out.neg.normalize(0.0) > 0.0 && out.neg.normalize(0.0) < 1.0);

                assert!(out.all_neg.min <= -90.0 && (out.all_neg.max - 0.0).abs() < 1e-5);
                assert!(!out.all_neg.crosses_zero());

                assert_eq!(
                    (out.forced.min, out.forced.max, out.forced.ticks.len()),
                    (-10.0, 100.0, 5)
                );

                assert!(out.constant.min < 5.0 && out.constant.max > 5.0);
                assert!(out.inverted.min <= -20.0 && out.inverted.max >= 80.0);
                assert!(out.non_finite.min.is_finite() && out.non_finite.max > out.non_finite.min);

                assert_eq!((out.log.min, out.log.max), (1.0, 1000.0));
                assert!((out.log.normalize(10.0) - 1.0 / 3.0).abs() < 1e-4);
                assert!((out.log.normalize(100.0) - 2.0 / 3.0).abs() < 1e-4);

                assert!(out.log_neg.min > 0.0 && out.log_neg.max >= 50.0);
            }
            "Compact currency, Percent, and Fixed unit ValueFormat configurations" => {
                self.format_inputs = Some(FormatInputs {
                    currency: ValueFormat {
                        notation: ValueNotation::Compact,
                        decimals: Some(1),
                        prefix: "$".into(),
                        suffix: "".into(),
                    },
                    pct: ValueFormat {
                        notation: ValueNotation::Percent,
                        decimals: Some(1),
                        ..ValueFormat::default()
                    },
                    ms: ValueFormat {
                        notation: ValueNotation::Fixed,
                        decimals: Some(2),
                        prefix: "".into(),
                        suffix: " ms".into(),
                    },
                });
                self.format_outputs = None;
            }
            "positive, negative, billion-scale, negative-zero, and NaN/Inf values are formatted" =>
            {
                let inp = self.format_inputs.as_ref().expect("format inputs");
                self.format_outputs = Some(FormatOutputs {
                    currency_k: inp.currency.format(1_500.0),
                    currency_neg_m: inp.currency.format(-2_400_000.0),
                    currency_b: inp.currency.format(3_200_000_000.0),
                    currency_nan: inp.currency.format(f32::NAN),
                    currency_inf: inp.currency.format(f32::INFINITY),
                    currency_neg_inf: inp.currency.format(f32::NEG_INFINITY),
                    pct_62_5: inp.pct.format(62.5),
                    ms_12_345: inp.ms.format(12.345),
                    ms_neg_zero: inp.ms.format(-0.0),
                });
            }
            "formatted strings match exact human-readable outputs and non-finite values return \"—\"" =>
            {
                let out = self.format_outputs.as_ref().expect("formats evaluated");
                assert_eq!(out.currency_k, "$1.5k");
                assert_eq!(out.currency_neg_m, "-$2.4M");
                assert_eq!(out.currency_b, "$3.2B");
                assert_eq!(out.currency_nan, "—");
                assert_eq!(out.currency_inf, "—");
                assert_eq!(out.currency_neg_inf, "—");
                assert_eq!(out.pct_62_5, "62.5%");
                assert_eq!(out.ms_12_345, "12.35 ms");
                assert_eq!(out.ms_neg_zero, "0.00 ms");
            }
            "a zoomable two-series line chart with interactive legend and 10 data points" => {
                let mut spec = base_line_spec();
                spec.zoomable = true;
                spec.labels = (0..10).map(|i| format!("D{i}")).collect();
                spec.series[0].values = (0..10).map(|i| (i * 10) as f32).collect();
                spec.series[1].values = (0..10).map(|i| (100 - i * 5) as f32).collect();
                self.interactive_spec = Some(spec);
                self.interactive_state = ChartState::default();
                self.interaction_outputs = None;
            }
            "the user clicks a legend item, scrolls to zoom, drag-pans, resets zoom via double-click and Reset pill, and clicks datum index 5" =>
            {
                let spec = self.interactive_spec.as_ref().expect("interactive_spec");
                let size = Size::new(400.0, 220.0);
                let scene = render_chart_scene(spec, &self.interactive_state, size, false);
                let legend_hit_count = scene.legend_hits.len();

                let legend_pt = Point::new(
                    scene.legend_hits[0].rect.x + 6.0,
                    scene.legend_hits[0].rect.y + 6.0,
                );
                let toggle = self
                    .interactive_state
                    .on_pointer_down(legend_pt, &scene, spec, 1);
                let hidden_after_first_click = self.interactive_state.is_series_hidden(0);
                self.interactive_state
                    .on_pointer_down(legend_pt, &scene, spec, 1);
                let hidden_after_second_click = self.interactive_state.is_series_hidden(0);

                // Scroll zoom + drag pan + double click reset + Reset Zoom pill click
                let scroll_zoom_changed =
                    self.interactive_state
                        .on_scroll(Point::new(200.0, 120.0), 1.0, size, spec);
                let zoomed_after_scroll = self.interactive_state.is_zoomed();
                let (zoom_start_before_pan, zoom_end_before_pan) = (
                    self.interactive_state.zoom_start,
                    self.interactive_state.zoom_end,
                );
                let zoomed = render_chart_scene(spec, &self.interactive_state, size, false);
                let plot = zoomed.plot_rect.expect("plot_rect");
                let anchor = Point::new(plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
                self.interactive_state
                    .on_pointer_down(anchor, &zoomed, spec, 1);
                let panning_during_drag = self.interactive_state.is_panning;
                let pan_moved = self.interactive_state.on_pointer_move(
                    Some(Point::new(anchor.x - 45.0, anchor.y)),
                    size,
                    spec,
                );
                let (zoom_start_after_pan, zoom_end_after_pan) = (
                    self.interactive_state.zoom_start,
                    self.interactive_state.zoom_end,
                );
                let pointer_up_handled = self.interactive_state.on_pointer_up();
                let panning_after_up = self.interactive_state.is_panning;

                let dbl = self
                    .interactive_state
                    .on_pointer_down(anchor, &zoomed, spec, 2);
                let zoomed_after_dblclick = self.interactive_state.is_zoomed();

                let _ = self
                    .interactive_state
                    .on_scroll(Point::new(200.0, 120.0), 1.0, size, spec);
                let zoomed2 = render_chart_scene(spec, &self.interactive_state, size, false);
                let reset_rect = zoomed2.reset_zoom_rect.expect("reset_zoom_rect");
                let pill = self.interactive_state.on_pointer_down(
                    Point::new(reset_rect.x + 4.0, reset_rect.y + 4.0),
                    &zoomed2,
                    spec,
                    1,
                );
                let zoomed_after_pill = self.interactive_state.is_zoomed();

                // Hover & click index 5
                let base_plot = scene.plot_rect.expect("base plot_rect");
                let target_pt = Point::new(
                    base_plot.x + base_plot.width * (5.0 / 9.0),
                    base_plot.y + base_plot.height * 0.5,
                );
                let _ = self
                    .interactive_state
                    .on_pointer_move(Some(target_pt), size, spec);
                let hover_scene = render_chart_scene(spec, &self.interactive_state, size, false);
                let click = self
                    .interactive_state
                    .on_pointer_down(target_pt, &hover_scene, spec, 1);

                self.interaction_outputs = Some(InteractionOutputs {
                    legend_hit_count,
                    toggle_redraw: toggle.needs_redraw,
                    hidden_after_first_click,
                    hidden_after_second_click,
                    scroll_zoom_changed,
                    zoomed_after_scroll,
                    zoom_start_before_pan,
                    zoom_end_before_pan,
                    panning_during_drag,
                    pan_moved,
                    zoom_start_after_pan,
                    zoom_end_after_pan,
                    pointer_up_handled,
                    panning_after_up,
                    dblclick_redraw: dbl.needs_redraw,
                    zoomed_after_dblclick,
                    pill_redraw: pill.needs_redraw,
                    zoomed_after_pill,
                    clicked_event: click.clicked_point,
                });
            }
            "series visibility toggles, zoom bounds narrow and pan, zoom resets cleanly, and clicking produces the exact ChartClickEvent for D5" =>
            {
                let out = self
                    .interaction_outputs
                    .as_ref()
                    .expect("interactions executed");
                assert_eq!(out.legend_hit_count, 2);
                assert!(out.toggle_redraw);
                assert!(out.hidden_after_first_click);
                assert!(!out.hidden_after_second_click);
                assert!(out.scroll_zoom_changed);
                assert!(out.zoomed_after_scroll);
                assert!(out.panning_during_drag);
                assert!(out.pan_moved);
                assert!(
                    out.zoom_start_after_pan > out.zoom_start_before_pan
                        && out.zoom_end_after_pan > out.zoom_end_before_pan
                );
                assert!(out.pointer_up_handled);
                assert!(!out.panning_after_up);
                assert!(out.dblclick_redraw);
                assert!(!out.zoomed_after_dblclick);
                assert!(out.pill_redraw);
                assert!(!out.zoomed_after_pill);

                let clicked = out.clicked_event.as_ref().expect("ChartClickEvent");
                assert_eq!(clicked.point_index, 5);
                assert_eq!(clicked.label, "D5");
            }
            "an animated line chart containing a NaN gap and clean anim_debug and chart_debug registries" =>
            {
                self.debug_guard = Some(ChartDebugGuard::lock());
                let mut spec = base_line_spec();
                spec.animate = true;
                self.transition_spec = Some(spec);
                self.transition_outputs = None;
            }
            "identical NaN specs re-sync, data updates animate, anim_debug controls apply, and global plus per-chart overrides are set" =>
            {
                let mut spec = self.transition_spec.clone().expect("transition_spec");
                let mut state = ChartState::default();
                let nan_sync_first = state.sync_spec(&spec);
                let nan_sync_second = state.sync_spec(&spec);

                draki_runtime::anim_debug::set_anim_time_scale(0.5);
                let half_scale_active = state.tick(true, 0.65);
                let half_scale_elapsed = state.elapsed;
                draki_runtime::anim_debug::set_anim_time_scale(1.0);
                let normal_scale_active = state.tick(true, 0.4);

                spec.series[0].values = vec![100.0, 200.0, 300.0, 400.0];
                let update_sync_triggered = state.sync_spec(&spec);
                let mid_tick_active = state.tick(true, 0.1);
                let mid_interp_first = state.interpolated_values(&spec)[0][0];
                let final_tick_active = state.tick(true, 0.3);
                let final_interp_series0 = state.interpolated_values(&spec)[0].clone();

                draki_runtime::chart_debug::set_chart_override(
                    "__global__".into(),
                    draki_runtime::chart_debug::ChartOverride {
                        show_grid: Some(false),
                        show_legend: Some(false),
                        ..Default::default()
                    },
                );
                draki_runtime::chart_debug::set_chart_override(
                    "page:Dash#1".into(),
                    draki_runtime::chart_debug::ChartOverride {
                        show_grid: Some(true),
                        smooth: Some(false),
                        ..Default::default()
                    },
                );
                let effective_spec = effective_chart_spec(&spec, Some("page:Dash#1"));
                state.report_devtools_if_changed("page:Dash#1", &effective_spec, true);
                let live_snapshots = draki_runtime::chart_debug::live_charts();

                self.transition_outputs = Some(TransitionDebugOutputs {
                    nan_sync_first,
                    nan_sync_second,
                    half_scale_active,
                    half_scale_elapsed,
                    normal_scale_active,
                    update_sync_triggered,
                    mid_tick_active,
                    mid_interp_first,
                    final_tick_active,
                    final_interp_series0,
                    effective_spec,
                    live_snapshots,
                });
            }
            "NaN re-sync does not spuriously animate, data transitions interpolate smoothly, per-chart overrides beat __global__, and live snapshots report accurate stats" =>
            {
                let out = self
                    .transition_outputs
                    .as_ref()
                    .expect("transition/debug outputs");
                assert!(!out.nan_sync_first);
                assert!(!out.nan_sync_second);
                assert!(out.half_scale_active);
                assert!((out.half_scale_elapsed - 0.325).abs() < 1e-4);
                assert!(!out.normal_scale_active);
                assert!(out.update_sync_triggered);
                assert!(out.mid_tick_active);
                assert!(out.mid_interp_first > -25.0 && out.mid_interp_first < 100.0);
                assert!(!out.final_tick_active);
                assert_eq!(out.final_interp_series0, vec![100.0, 200.0, 300.0, 400.0]);
                assert!(out.effective_spec.show_grid);
                assert!(!out.effective_spec.show_legend);
                assert!(!out.effective_spec.smooth);
                assert_eq!(out.effective_spec.curve, CurveMode::Linear);
                assert_eq!(out.live_snapshots.len(), 1);
                assert_eq!(out.live_snapshots[0].chart_id, "page:Dash#1");
                assert_eq!(out.live_snapshots[0].series[0].sum, 1000.0);
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_chart_rust() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_motion_and_chart.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<ChartWorld>(&feature, "chart-rs", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 5, "expected 5 @chart-rs scenarios");
}
