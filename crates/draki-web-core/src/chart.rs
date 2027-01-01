//! `draki-chart` SVG rendering integration for `draki-web-core`.

use draki_chart::state::CHART_ENTRANCE_DURATION_SECS;
use draki_chart::{
    ChartSpec, ChartState, Size, build_live_chart_snapshot, effective_chart_spec_cow,
    render_chart_scene, scene_to_svg,
};

/// Renders a [`ChartSpec`] with interactive [`ChartState`] into a standalone SVG string.
pub fn render_chart_svg(
    spec: &ChartSpec,
    state: &mut ChartState,
    width: f32,
    height: f32,
    is_dark: bool,
) -> String {
    render_chart_svg_with_debug_id(spec, state, width, height, is_dark, None)
}

/// Renders a [`ChartSpec`] with optional DevTools `chart_id`, applying live
/// `draki_runtime::chart_debug` overrides and reporting telemetry identically to Iced and GPUI.
pub fn render_chart_svg_with_debug_id(
    spec: &ChartSpec,
    state: &mut ChartState,
    width: f32,
    height: f32,
    is_dark: bool,
    chart_id: Option<&str>,
) -> String {
    let effective = match chart_id {
        Some(id) if !id.is_empty() => {
            let resolved = effective_chart_spec_cow(spec, Some(id));
            draki_runtime::chart_debug::report_live_chart(build_live_chart_snapshot(
                id,
                resolved.as_ref(),
                is_dark,
            ));
            resolved
        }
        _ => std::borrow::Cow::Borrowed(spec),
    };
    state.sync_spec(effective.as_ref());
    let size = Size::new(width.max(1.0), height.max(1.0));
    let scene = render_chart_scene(effective.as_ref(), state, size, is_dark);
    scene_to_svg(&scene)
}

/// Renders a stateless [`ChartSpec`] snapshot into an SVG string with completed entrance animation.
pub fn render_static_chart_svg(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    is_dark: bool,
) -> String {
    render_static_chart_svg_with_debug_id(spec, width, height, is_dark, None)
}

/// Renders a stateless [`ChartSpec`] snapshot with optional DevTools `chart_id` override and telemetry.
pub fn render_static_chart_svg_with_debug_id(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    is_dark: bool,
    chart_id: Option<&str>,
) -> String {
    let mut state = ChartState::default();
    state.elapsed = CHART_ENTRANCE_DURATION_SECS;
    render_chart_svg_with_debug_id(spec, &mut state, width, height, is_dark, chart_id)
}
