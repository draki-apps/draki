//! Targeted regression tests for sub-micro log-scale normalization, 100k-point
//! series layout sampling, and extreme stacked bar/area animation safety.

use draki_chart::*;

#[test]
fn sub_micro_and_subnormal_log_scale_normalizes_accurately() {
    let sub_micro = NumericScale::from_range(1.5e-12, 8.5e-9, 5, false, AxisScale::Log, None, None);
    assert!(sub_micro.min.is_finite() && sub_micro.max.is_finite());
    assert!((sub_micro.min - 1e-12).abs() < 1e-15);
    assert!((sub_micro.max - 1e-8).abs() < 1e-11);
    assert!((sub_micro.normalize(1e-10) - 0.5).abs() < 1e-3);
    assert!((sub_micro.normalize(1e-11) - 0.25).abs() < 1e-3);
    assert!((sub_micro.normalize(1e-9) - 0.75).abs() < 1e-3);

    let subnormal = NumericScale::from_range(1e-42, 1e-34, 5, false, AxisScale::Log, None, None);
    assert!(subnormal.min.is_finite() && subnormal.max.is_finite());
    assert!(subnormal.max > subnormal.min);
    assert!(subnormal.normalize(1e-36) > 0.0 && subnormal.normalize(1e-36) < 1.0);
    assert!(subnormal.ticks.iter().all(|t| t.is_finite() && *t > 0.0));
}

#[test]
fn huge_series_100k_points_and_extreme_animated_stacks_stay_finite() {
    let n = 100_000usize;
    let labels: Vec<String> = (0..n).map(|i| format!("T{i:06}")).collect();
    let values: Vec<f32> = (0..n).map(|i| (i as f32 * 0.01).sin() * 100.0).collect();
    let spec = ChartSpec {
        kind: ChartKind::Line,
        labels,
        series: vec![ChartSeries {
            label: "Huge".into(),
            values,
            ..ChartSeries::default()
        }],
        animate: false,
        show_tooltip: true,
        ..ChartSpec::default()
    };
    let mut state = ChartState::default();
    state.cursor = Some(Point::new(220.0, 120.0));
    let scene = render_chart_scene(&spec, &state, Size::new(420.0, 240.0), false);
    assert!(scene.hovered_click.is_some());
    assert!(scene.plot_rect.is_some());

    // Extreme finite stacked bar & area values during start/mid entrance animation
    // must never emit NaN/Inf coordinates from `Inf * 0.0` or `f32::MAX + f32::MAX`.
    for kind in [ChartKind::Bar, ChartKind::Area] {
        let extreme_stack = ChartSpec {
            kind,
            stacking: StackingMode::Stacked,
            labels: vec!["A".into(), "B".into()],
            series: vec![
                ChartSeries {
                    label: "Huge1".into(),
                    values: vec![f32::MAX * 0.6, f32::MAX * 0.6],
                    ..ChartSeries::default()
                },
                ChartSeries {
                    label: "Huge2".into(),
                    values: vec![f32::MAX * 0.6, f32::MAX * 0.6],
                    ..ChartSeries::default()
                },
            ],
            animate: true,
            ..ChartSpec::default()
        };
        let mut anim_state = ChartState::default();
        anim_state.sync_spec(&extreme_stack);
        for dt in [0.0, 0.25] {
            anim_state.tick(true, dt);
            let sc =
                render_chart_scene(&extreme_stack, &anim_state, Size::new(360.0, 220.0), false);
            let svg = scene_to_svg(&sc);
            assert!(
                !svg.contains("NaN") && !svg.contains("inf"),
                "{kind:?} extreme stack at dt={dt} emitted non-finite SVG"
            );
        }
    }
}
