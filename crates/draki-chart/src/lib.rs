//! Engine-agnostic data visualization kernel for Draki (`@draki/chart`).
//!
//! Pure Rust with zero GUI dependencies (only `draki-runtime` for live DevTools
//! telemetry and animation debug controls). Produces a backend-neutral 2D
//! [`ChartScene`] display list that thin engine adapters (`draki-iced-core`,
//! `draki-gpui-core`, SVG export, etc.) paint directly onto their native canvas.

pub mod render;
pub mod scale;
pub mod scene;
pub mod spec;
pub mod state;
pub mod svg;

pub use render::{render_chart_scene, render_chart_scene_with_cursor};
pub use scale::NumericScale;
pub use scene::{
    ChartScene, ChartThemePalette, DrawCommand, LegendHitItem, PathCmd, Point, Rect, Size,
    StrokeStyle, TextAlignH, TextAlignV, TextCmd, estimate_text_width,
};
pub use spec::{
    AxisScale, AxisSide, AxisSpec, ChartClickEvent, ChartColor, ChartKind, ChartSeries, ChartSpec,
    CurveMode, LegendPosition, RefAxis, ReferenceBand, ReferenceLine, SeriesKind, StackingMode,
    ValueFormat, ValueNotation, apply_chart_override, build_live_chart_snapshot,
    default_dark_palette, default_light_palette, effective_chart_spec, effective_chart_spec_cow,
    snapshot_matches_spec,
};
pub use state::{ChartState, PointerDownOutcome};
pub use svg::scene_to_svg;
