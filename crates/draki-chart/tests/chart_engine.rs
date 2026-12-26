use std::sync::{Mutex, MutexGuard};

use draki_chart::*;

static DEBUG_LOCK: Mutex<()> = Mutex::new(());

struct DebugGuard {
    _guard: MutexGuard<'static, ()>,
}

impl DebugGuard {
    fn lock() -> Self {
        let guard = DEBUG_LOCK.lock().expect("chart_engine debug lock poisoned");
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
        Self { _guard: guard }
    }
}

impl Drop for DebugGuard {
    fn drop(&mut self) {
        draki_runtime::anim_debug::reset_anim_debug();
        draki_runtime::chart_debug::clear_chart_override(None);
        draki_runtime::chart_debug::clear_live_charts();
    }
}

fn sample_line_spec() -> ChartSpec {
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

#[test]
fn numeric_scale_handles_negative_ranges_custom_bounds_edge_cases_and_log() {
    let neg = NumericScale::from_range(-42.0, 38.0, 5, true, AxisScale::Linear, None, None);
    assert!(neg.min <= -42.0);
    assert!(neg.max >= 38.0);
    assert!(neg.crosses_zero());
    assert!((neg.baseline() - 0.0).abs() < 1e-5);
    assert!(neg.normalize(0.0) > 0.0 && neg.normalize(0.0) < 1.0);

    let all_neg = NumericScale::from_range(-90.0, -12.0, 5, true, AxisScale::Linear, None, None);
    assert!(all_neg.min <= -90.0);
    assert!((all_neg.max - 0.0).abs() < 1e-5);
    assert!(!all_neg.crosses_zero());

    let forced = NumericScale::from_range(
        10.0,
        20.0,
        5,
        false,
        AxisScale::Linear,
        Some(-10.0),
        Some(100.0),
    );
    assert_eq!(forced.min, -10.0);
    assert_eq!(forced.max, 100.0);
    assert_eq!(forced.ticks.len(), 5);

    // Constant, inverted, and non-finite inputs recover cleanly to finite spans.
    let constant = NumericScale::from_range(5.0, 5.0, 4, false, AxisScale::Linear, None, None);
    assert!(constant.min < 5.0 && constant.max > 5.0);
    let inverted = NumericScale::from_range(80.0, -20.0, 4, true, AxisScale::Linear, None, None);
    assert!(inverted.min <= -20.0 && inverted.max >= 80.0);
    let non_finite =
        NumericScale::from_range(f32::NAN, f32::INFINITY, 4, true, AxisScale::Linear, None, None);
    assert!(non_finite.min.is_finite() && non_finite.max > non_finite.min);

    // Log scale maps decades linearly and falls back safely when raw_min <= 0.
    let log = NumericScale::from_range(2.0, 850.0, 5, false, AxisScale::Log, None, None);
    assert_eq!(log.min, 1.0);
    assert_eq!(log.max, 1000.0);
    assert!((log.normalize(10.0) - 1.0 / 3.0).abs() < 1e-4);
    assert!((log.normalize(100.0) - 2.0 / 3.0).abs() < 1e-4);

    let log_zero = NumericScale::from_range(-5.0, 50.0, 5, false, AxisScale::Log, None, None);
    assert!(log_zero.min > 0.0 && log_zero.max >= 50.0);
}

#[test]
fn value_format_supports_compact_currency_percent_fixed_billions_and_non_finite() {
    let currency = ValueFormat {
        notation: ValueNotation::Compact,
        decimals: Some(1),
        prefix: "$".into(),
        suffix: "".into(),
    };
    assert_eq!(currency.format(1_500.0), "$1.5k");
    assert_eq!(currency.format(-2_400_000.0), "-$2.4M");
    assert_eq!(currency.format(3_200_000_000.0), "$3.2B");
    assert_eq!(currency.format(f32::NAN), "—");
    assert_eq!(currency.format(f32::INFINITY), "—");
    assert_eq!(currency.format(f32::NEG_INFINITY), "—");

    let pct = ValueFormat {
        notation: ValueNotation::Percent,
        decimals: Some(1),
        ..ValueFormat::default()
    };
    assert_eq!(pct.format(62.5), "62.5%");

    let ms = ValueFormat {
        notation: ValueNotation::Fixed,
        decimals: Some(2),
        prefix: "".into(),
        suffix: " ms".into(),
    };
    assert_eq!(ms.format(12.345), "12.35 ms");
    assert_eq!(ms.format(-0.0), "0.00 ms");
}

#[test]
fn renders_all_chart_kinds_with_expected_geometry_annotations_and_finite_svg() {
    let size = Size::new(420.0, 240.0);
    let mut state = ChartState::default();
    state.cursor = Some(Point::new(210.0, 120.0));

    let line_spec = sample_line_spec();
    let area_pct_spec = ChartSpec {
        kind: ChartKind::Area,
        stacking: StackingMode::Percent,
        ..sample_line_spec()
    };
    let stacked_bar_spec = ChartSpec {
        kind: ChartKind::Bar,
        stacking: StackingMode::Stacked,
        show_values: true,
        ..sample_line_spec()
    };
    let horiz_bar_spec = ChartSpec {
        kind: ChartKind::Bar,
        horizontal: true,
        show_values: true,
        ..sample_line_spec()
    };
    let combo_spec = ChartSpec {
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
    };
    let donut_spec = ChartSpec {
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
    };
    let scatter_spec = ChartSpec {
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
    };
    let radar_spec = ChartSpec {
        kind: ChartKind::Radar,
        labels: vec![
            "Speed".into(),
            "Memory".into(),
            "Safety".into(),
            "DX".into(),
            "Ecosystem".into(),
        ],
        series: vec![
            ChartSeries {
                label: "Draki".into(),
                values: vec![95.0, 92.0, 98.0, 88.0, 75.0],
                ..ChartSeries::default()
            },
            ChartSeries {
                label: "WebView".into(),
                values: vec![60.0, 40.0, 70.0, 85.0, 95.0],
                ..ChartSeries::default()
            },
        ],
        show_legend: true,
        animate: false,
        ..ChartSpec::default()
    };
    let radial_spec = ChartSpec {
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
    };
    let spark_spec = ChartSpec {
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
    };

    let all_specs = [
        &line_spec,
        &area_pct_spec,
        &stacked_bar_spec,
        &horiz_bar_spec,
        &combo_spec,
        &donut_spec,
        &scatter_spec,
        &radar_spec,
        &radial_spec,
        &spark_spec,
    ];

    for spec in all_specs {
        let scene = render_chart_scene(spec, &state, size, false);
        let svg = scene_to_svg(&scene);
        assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
        assert!(
            !svg.contains("No data available"),
            "{:?} fell back to empty state",
            spec.kind
        );
        assert!(
            !svg.contains("NaN") && !svg.contains("inf"),
            "{:?} emitted non-finite SVG coordinates",
            spec.kind
        );
        let has_geometry = scene.commands.iter().any(|c| {
            matches!(
                c,
                DrawCommand::FillPath { .. }
                    | DrawCommand::StrokePath { .. }
                    | DrawCommand::FillCircle { .. }
            )
        });
        assert!(has_geometry, "{:?} emitted no data geometry", spec.kind);
    }

    // Kind-specific structural assertions:
    // 1. Line with dashed series & NaN gap splits strokes and emits stroke-dasharray.
    let line_svg = scene_to_svg(&render_chart_scene(&line_spec, &state, size, false));
    assert!(line_svg.contains("stroke-dasharray="));

    // 2. Percent-stacked Area renders 100% axis tick.
    let area_svg = scene_to_svg(&render_chart_scene(&area_pct_spec, &state, size, false));
    assert!(area_svg.contains(">100%<"));

    // 3. Combo renders escaped XML reference line label, reference band, and right-axis ticks.
    let combo_svg = scene_to_svg(&render_chart_scene(&combo_spec, &state, size, true));
    assert!(combo_svg.contains("Target &amp; Goal"));
    assert!(combo_svg.contains("Goal Band"));
    assert!(combo_svg.contains(">30%<") || combo_svg.contains(">25%<"));

    // 4. Donut renders 3 slices (FillPath) and center total "100".
    let donut_scene = render_chart_scene(&donut_spec, &state, size, false);
    let slice_count = donut_scene
        .commands
        .iter()
        .filter(|c| matches!(c, DrawCommand::FillPath { .. }))
        .count();
    assert_eq!(slice_count, 3);
    assert!(scene_to_svg(&donut_scene).contains(">100<"));

    // 5. Scatter renders distinct bubble radii for size_values [10, 30, 80].
    let scatter_scene = render_chart_scene(&scatter_spec, &state, size, false);
    let mut bubble_radii: Vec<f32> = scatter_scene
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

    // 6. Tiny viewport (<4px) produces empty scene; empty series renders custom empty_text.
    let tiny = render_chart_scene(&line_spec, &state, Size::new(2.0, 2.0), false);
    assert!(tiny.commands.is_empty());
    let empty_spec = ChartSpec {
        empty_text: Some("Nothing recorded".into()),
        ..ChartSpec::default()
    };
    let empty_svg = scene_to_svg(&render_chart_scene(&empty_spec, &state, size, false));
    assert!(empty_svg.contains("Nothing recorded"));
}

#[test]
fn interactive_legend_toggle_zoom_pan_and_point_click_work() {
    let mut spec = sample_line_spec();
    spec.zoomable = true;
    spec.labels = (0..10).map(|i| format!("D{i}")).collect();
    spec.series[0].values = (0..10).map(|i| (i * 10) as f32).collect();
    spec.series[1].values = (0..10).map(|i| (100 - i * 5) as f32).collect();

    let size = Size::new(400.0, 220.0);
    let mut state = ChartState::default();
    let scene = render_chart_scene(&spec, &state, size, false);
    assert_eq!(scene.legend_hits.len(), 2);

    let visible_strokes = |sc: &ChartScene| {
        sc.commands
            .iter()
            .filter(|c| matches!(c, DrawCommand::StrokePath { .. }))
            .count()
    };
    assert_eq!(visible_strokes(&scene), 2);

    // Clicking first legend entry toggles series 0 hidden and removes its stroke from the scene.
    let legend_pt = Point::new(
        scene.legend_hits[0].rect.x + 6.0,
        scene.legend_hits[0].rect.y + 6.0,
    );
    let outcome = state.on_pointer_down(legend_pt, &scene, &spec, 1);
    assert!(outcome.needs_redraw);
    assert!(outcome.clicked_point.is_none());
    assert!(state.is_series_hidden(0));
    assert!(!state.is_series_hidden(1));
    assert_eq!(
        visible_strokes(&render_chart_scene(&spec, &state, size, false)),
        1
    );

    // Toggle back visible.
    state.on_pointer_down(legend_pt, &scene, &spec, 1);
    assert!(!state.is_series_hidden(0));

    // Scroll in to zoom -> narrows [zoom_start, zoom_end] around cursor; drag-pan shifts window.
    assert!(state.on_scroll(Point::new(200.0, 120.0), 1.0, size, &spec));
    assert!(state.is_zoomed());
    let (z0, z1) = (state.zoom_start, state.zoom_end);
    assert!(z1 - z0 < 0.95 && z0 >= 0.0 && z1 <= 1.0);

    let zoomed_scene = render_chart_scene(&spec, &state, size, false);
    let plot = zoomed_scene.plot_rect.expect("zoomed plot_rect");
    let pan_anchor = Point::new(plot.x + plot.width * 0.5, plot.y + plot.height * 0.5);
    state.on_pointer_down(pan_anchor, &zoomed_scene, &spec, 1);
    assert!(state.is_panning);
    assert!(state.on_pointer_move(
        Some(Point::new(pan_anchor.x - 45.0, pan_anchor.y)),
        size,
        &spec
    ));
    assert!(state.zoom_start > z0 && state.zoom_end > z1);
    assert!(state.on_pointer_up());
    assert!(!state.is_panning);

    // Double-click inside plot resets zoom; zoom again and test Reset Zoom pill click too.
    let reset_dbl = state.on_pointer_down(pan_anchor, &zoomed_scene, &spec, 2);
    assert!(reset_dbl.needs_redraw);
    assert!(!state.is_zoomed());

    assert!(state.on_scroll(Point::new(200.0, 120.0), 1.0, size, &spec));
    let zoomed_again = render_chart_scene(&spec, &state, size, false);
    let reset_rect = zoomed_again
        .reset_zoom_rect
        .expect("reset zoom pill should be rendered when zoomed");
    let reset_outcome = state.on_pointer_down(
        Point::new(reset_rect.x + 4.0, reset_rect.y + 4.0),
        &zoomed_again,
        &spec,
        1,
    );
    assert!(reset_outcome.needs_redraw);
    assert!(!state.is_zoomed());

    // Hover exact index 5 of 10 (5/9 along plot width) and click -> verifies exact ChartClickEvent.
    let base_plot = scene.plot_rect.expect("base plot_rect");
    let target_pt = Point::new(
        base_plot.x + base_plot.width * (5.0 / 9.0),
        base_plot.y + base_plot.height * 0.5,
    );
    assert!(state.on_pointer_move(Some(target_pt), size, &spec));
    let hover_scene = render_chart_scene(&spec, &state, size, false);
    let click_outcome = state.on_pointer_down(target_pt, &hover_scene, &spec, 1);
    let clicked = click_outcome
        .clicked_point
        .expect("clicking hovered plot should produce ChartClickEvent");
    assert_eq!(clicked.point_index, 5);
    assert_eq!(clicked.label, "D5");
    assert_eq!(clicked.value, spec.series[clicked.series_index].values[5]);
    assert_eq!(clicked.series_label, spec.series[clicked.series_index].label);
}

#[test]
fn smooth_data_update_transition_nan_idempotency_and_devtools_integration() {
    let _guard = DebugGuard::lock();
    let mut spec = sample_line_spec();
    spec.animate = true;

    let mut state = ChartState::default();
    assert!(!state.sync_spec(&spec)); // initial mount does not trigger update transition
    // Re-syncing identical spec containing f32::NAN must NOT falsely trigger a transition.
    assert!(!state.sync_spec(&spec));

    // Advance entrance animation halfway (0.5x scale).
    draki_runtime::anim_debug::set_anim_time_scale(0.5);
    assert!(state.tick(true, 0.65));
    assert!((state.elapsed - 0.325).abs() < 1e-4);

    // Pause freezes elapsed time; scrub overrides progress deterministically.
    draki_runtime::anim_debug::set_anim_paused(true);
    assert!(!state.tick(true, 0.5));
    assert!((state.elapsed - 0.325).abs() < 1e-4);
    draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.0));
    assert_eq!(state.entrance_progress(true), 0.0);
    draki_runtime::anim_debug::set_anim_scrub_secs(None);
    draki_runtime::anim_debug::set_anim_paused(false);

    // Finish entrance: 0.325 + 0.1 = 0.425 (< 0.65 -> still animating), + 0.25 -> 0.65 (done).
    draki_runtime::anim_debug::set_anim_time_scale(1.0);
    assert!(state.tick(true, 0.1));
    assert!((state.elapsed - 0.425).abs() < 1e-4);
    assert!(!state.tick(true, 0.25));
    assert!((state.entrance_progress(true) - 1.0).abs() < 1e-4);

    // Mutate data -> triggers smooth 0.35s data transition and settles cleanly.
    spec.series[0].values = vec![100.0, 200.0, 300.0, 400.0];
    assert!(state.sync_spec(&spec));
    assert!(state.tick(true, 0.1));
    let mid = state.interpolated_values(&spec);
    assert!(mid[0][0] > -25.0 && mid[0][0] < 100.0);
    assert!(mid[0][3] > -10.0 && mid[0][3] < 400.0);
    assert!(!state.tick(true, 0.3));
    assert_eq!(state.interpolated_values(&spec)[0], vec![100.0, 200.0, 300.0, 400.0]);

    // Replay resets entrance back to 0.
    draki_runtime::anim_debug::trigger_anim_replay();
    assert!(state.tick(true, 0.0));
    assert!((state.elapsed - 0.0).abs() < 1e-5);

    // Global + per-chart DevTools override precedence + live snapshot reporting.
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
    let eff = effective_chart_spec(&spec, Some("page:Dash#1"));
    assert!(eff.show_grid); // per-chart wins over global
    assert!(!eff.show_legend); // inherited from global
    assert!(!eff.smooth);
    assert_eq!(eff.curve, CurveMode::Linear);

    state.report_devtools_if_changed("page:Dash#1", &eff, true);
    let live = draki_runtime::chart_debug::live_charts();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].chart_id, "page:Dash#1");
    assert_eq!(live[0].series[0].sum, 1000.0);
}
