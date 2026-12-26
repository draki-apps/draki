//! `draki-chart` SVG rendering integration for `draki-web-core`.

use draki_chart::state::CHART_ENTRANCE_DURATION_SECS;
use draki_chart::{ChartSpec, ChartState, Size, render_chart_scene, scene_to_svg};

/// Renders a [`ChartSpec`] with interactive [`ChartState`] into a standalone SVG string.
pub fn render_chart_svg(
    spec: &ChartSpec,
    state: &mut ChartState,
    width: f32,
    height: f32,
    is_dark: bool,
) -> String {
    state.sync_spec(spec);
    let size = Size::new(width.max(1.0), height.max(1.0));
    let scene = render_chart_scene(spec, state, size, is_dark);
    scene_to_svg(&scene)
}

/// Renders a stateless [`ChartSpec`] snapshot into an SVG string with completed entrance animation.
pub fn render_static_chart_svg(
    spec: &ChartSpec,
    width: f32,
    height: f32,
    is_dark: bool,
) -> String {
    let mut state = ChartState::default();
    state.elapsed = CHART_ENTRANCE_DURATION_SECS;
    render_chart_svg(spec, &mut state, width, height, is_dark)
}
