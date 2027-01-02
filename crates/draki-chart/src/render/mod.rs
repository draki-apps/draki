//! Chart scene dispatcher and shared drawing primitives (legends, tooltips, curves, empty states).

pub mod cartesian;
pub mod polar;
pub mod scatter;

use std::borrow::Cow;

use crate::scale::safe_clamp_f32;
use crate::scene::{
    ChartScene, ChartThemePalette, DrawCommand, LegendHitItem, PathCmd, Point, Rect, Size,
    StrokeStyle, TextAlignH, TextAlignV, TextCmd, estimate_text_width,
};
use crate::spec::{ChartColor, ChartKind, ChartSpec, CurveMode, LegendPosition};
use crate::state::ChartState;

pub(crate) struct RenderContext<'a> {
    pub spec: &'a ChartSpec,
    pub state: &'a ChartState,
    pub cursor: Option<Point>,
    pub values: &'a [Cow<'a, [f32]>],
    pub palette: ChartThemePalette,
    pub is_dark: bool,
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarCapSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// Entry point rendering any [`ChartSpec`] + [`ChartState`] into an engine-agnostic [`ChartScene`].
pub fn render_chart_scene(
    spec: &ChartSpec,
    state: &ChartState,
    size: Size,
    is_dark: bool,
) -> ChartScene {
    render_chart_scene_with_cursor(spec, state, state.cursor, size, is_dark)
}

/// Renders a [`ChartScene`] with an explicit cursor override without cloning [`ChartState`].
pub fn render_chart_scene_with_cursor(
    spec: &ChartSpec,
    state: &ChartState,
    cursor: Option<Point>,
    size: Size,
    is_dark: bool,
) -> ChartScene {
    let mut scene = ChartScene::new(size);
    if !size.width.is_finite() || !size.height.is_finite() || size.width < 4.0 || size.height < 4.0
    {
        return scene;
    }
    let palette = ChartThemePalette::resolve(is_dark);
    let progress = state.entrance_progress(spec.animate);
    let interp_values = state.interpolated_values_cow(spec);
    let ctx = RenderContext {
        spec,
        state,
        cursor: cursor.filter(|p| p.x.is_finite() && p.y.is_finite()),
        values: &interp_values,
        palette,
        is_dark,
        progress,
    };

    match spec.kind {
        ChartKind::Donut => polar::render_donut(&ctx, &mut scene),
        ChartKind::Radar => polar::render_radar(&ctx, &mut scene),
        ChartKind::Radial => polar::render_radial(&ctx, &mut scene),
        ChartKind::Scatter => scatter::render_scatter(&ctx, &mut scene),
        ChartKind::Line
        | ChartKind::Area
        | ChartKind::Bar
        | ChartKind::Combo
        | ChartKind::Sparkline => cartesian::render_cartesian(&ctx, &mut scene),
    }

    if spec.zoomable && state.is_zoomed() {
        draw_reset_zoom_pill(&mut scene, palette);
    }

    scene
}

pub(crate) fn draw_empty_state(
    scene: &mut ChartScene,
    palette: ChartThemePalette,
    message: Option<&str>,
) {
    let text = message.unwrap_or("No data available");
    scene.push(DrawCommand::Text(TextCmd {
        content: text.to_string(),
        position: Point::new(scene.size.width * 0.5, scene.size.height * 0.5),
        color: palette.muted,
        size: 12.0,
        align_x: TextAlignH::Center,
        align_y: TextAlignV::Center,
        bold: false,
    }));
}

#[derive(Debug, Clone)]
pub(crate) struct LegendEntry<'a> {
    pub series_index: usize,
    pub label: Cow<'a, str>,
    pub color: ChartColor,
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LegendInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

/// Computes reserved padding insets for a legend box without drawing it yet.
pub(crate) fn measure_legend(
    entries: &[LegendEntry<'_>],
    position: LegendPosition,
    size: Size,
) -> LegendInsets {
    if entries.is_empty() {
        return LegendInsets::default();
    }
    match position {
        LegendPosition::Top => {
            let rows = count_horizontal_legend_rows(entries, (size.width - 24.0).max(60.0));
            LegendInsets {
                top: rows as f32 * 20.0 + 8.0,
                ..LegendInsets::default()
            }
        }
        LegendPosition::Bottom => {
            let rows = count_horizontal_legend_rows(entries, (size.width - 24.0).max(60.0));
            LegendInsets {
                bottom: rows as f32 * 20.0 + 8.0,
                ..LegendInsets::default()
            }
        }
        LegendPosition::Left => {
            let w = measure_vertical_legend_width(entries).min(size.width * 0.38);
            LegendInsets {
                left: w + 10.0,
                ..LegendInsets::default()
            }
        }
        LegendPosition::Right => {
            let w = measure_vertical_legend_width(entries).min(size.width * 0.38);
            LegendInsets {
                right: w + 10.0,
                ..LegendInsets::default()
            }
        }
    }
}

fn measure_vertical_legend_width(entries: &[LegendEntry<'_>]) -> f32 {
    entries
        .iter()
        .map(|e| estimate_text_width(&e.label, 11.0) + 24.0)
        .fold(80.0_f32, f32::max)
        .min(180.0)
}

fn count_horizontal_legend_rows(entries: &[LegendEntry<'_>], avail_w: f32) -> usize {
    let mut rows = 1usize;
    let mut x = 0.0_f32;
    for entry in entries {
        let item_w = estimate_text_width(&entry.label, 11.0) + 26.0;
        if x > 0.0 && x + item_w > avail_w {
            rows += 1;
            x = item_w;
        } else {
            x += item_w;
        }
    }
    rows
}

/// Draws legend items along `position` and records clickable [`LegendHitItem`] boxes on `scene`.
pub(crate) fn draw_legend(
    scene: &mut ChartScene,
    entries: Vec<LegendEntry<'_>>,
    position: LegendPosition,
    palette: ChartThemePalette,
    start_x_horizontal: f32,
) {
    if entries.is_empty() {
        return;
    }
    match position {
        LegendPosition::Top | LegendPosition::Bottom => {
            let avail_w = (scene.size.width - start_x_horizontal - 12.0).max(60.0);
            let rows = count_horizontal_legend_rows(&entries, avail_w);
            let base_y = if position == LegendPosition::Top {
                6.0
            } else {
                (scene.size.height - rows as f32 * 20.0 - 4.0).max(4.0)
            };
            let mut x = start_x_horizontal;
            let mut y = base_y;
            for entry in entries {
                let text_w = estimate_text_width(&entry.label, 11.0);
                let item_w = text_w + 24.0;
                if x > start_x_horizontal && x + item_w > scene.size.width - 8.0 {
                    x = start_x_horizontal;
                    y += 20.0;
                }
                draw_legend_item(scene, entry, x, y, item_w, palette);
                x += item_w + 4.0;
            }
        }
        LegendPosition::Left | LegendPosition::Right => {
            let col_w = measure_vertical_legend_width(&entries).min(scene.size.width * 0.38);
            let x = if position == LegendPosition::Left {
                8.0
            } else {
                (scene.size.width - col_w - 4.0).max(8.0)
            };
            let total_h = entries.len() as f32 * 20.0;
            let start_y = ((scene.size.height - total_h) * 0.5).max(12.0);
            for (idx, entry) in entries.into_iter().enumerate() {
                let y = start_y + idx as f32 * 20.0;
                draw_legend_item(scene, entry, x, y, col_w, palette);
            }
        }
    }
}

fn draw_legend_item(
    scene: &mut ChartScene,
    entry: LegendEntry<'_>,
    x: f32,
    y: f32,
    width: f32,
    palette: ChartThemePalette,
) {
    let swatch_col = if entry.hidden {
        entry.color.scale_alpha(0.28)
    } else {
        entry.color
    };
    let text_col = if entry.hidden {
        palette.muted.scale_alpha(0.45)
    } else {
        palette.muted
    };
    scene.push(DrawCommand::FillCircle {
        center: Point::new(x + 5.0, y + 7.5),
        radius: 3.8,
        color: swatch_col,
    });
    if entry.hidden {
        let strike_w = estimate_text_width(&entry.label, 11.0).min(width - 14.0);
        scene.push(DrawCommand::Text(TextCmd {
            content: entry.label.into_owned(),
            position: Point::new(x + 13.0, y + 7.5),
            color: text_col,
            size: 11.0,
            align_x: TextAlignH::Left,
            align_y: TextAlignV::Center,
            bold: false,
        }));
        scene.push(DrawCommand::Line {
            from: Point::new(x + 13.0, y + 7.5),
            to: Point::new(x + 13.0 + strike_w, y + 7.5),
            stroke: StrokeStyle::solid(text_col, 1.0),
        });
    } else {
        scene.push(DrawCommand::Text(TextCmd {
            content: entry.label.into_owned(),
            position: Point::new(x + 13.0, y + 7.5),
            color: text_col,
            size: 11.0,
            align_x: TextAlignH::Left,
            align_y: TextAlignV::Center,
            bold: false,
        }));
    }
    scene.legend_hits.push(LegendHitItem {
        series_index: entry.series_index,
        rect: Rect::new(x, y, width, 18.0),
    });
}

/// Draws a crisp floating tooltip card anchored near `anchor` with automatic viewport clamping.
pub(crate) fn draw_tooltip(
    scene: &mut ChartScene,
    anchor: Point,
    title: &str,
    rows: &[(ChartColor, String, String)],
    palette: ChartThemePalette,
) {
    if rows.is_empty() && title.is_empty() {
        return;
    }
    let anchor = Point::new(
        if anchor.x.is_finite() { anchor.x } else { 8.0 },
        if anchor.y.is_finite() { anchor.y } else { 8.0 },
    );
    let title_w = estimate_text_width(title, 11.5);
    let max_row_w = rows
        .iter()
        .map(|(_, k, v)| estimate_text_width(k, 10.5) + estimate_text_width(v, 10.5) + 36.0)
        .fold(0.0_f32, f32::max);
    let card_w = safe_clamp_f32(
        title_w.max(max_row_w),
        112.0,
        (scene.size.width - 12.0).max(112.0),
    ) + 20.0;
    let card_h = 26.0 + rows.len() as f32 * 17.5 + 4.0;

    let tx = if anchor.x + 14.0 + card_w <= scene.size.width - 4.0 {
        anchor.x + 14.0
    } else {
        (anchor.x - 14.0 - card_w).max(4.0)
    };
    let ty = safe_clamp_f32(
        anchor.y - card_h * 0.5,
        4.0,
        (scene.size.height - card_h - 4.0).max(4.0),
    );
    let card_rect = Rect::new(tx, ty, card_w, card_h);

    scene.push(DrawCommand::FillRect {
        rect: card_rect,
        color: palette.tooltip_bg,
        radius: 7.0,
    });
    scene.push(DrawCommand::StrokeRect {
        rect: card_rect,
        stroke: StrokeStyle::solid(palette.tooltip_border, 1.0),
        radius: 7.0,
    });
    scene.push(DrawCommand::Text(TextCmd {
        content: title.to_string(),
        position: Point::new(tx + 10.0, ty + 13.0),
        color: palette.text,
        size: 11.5,
        align_x: TextAlignH::Left,
        align_y: TextAlignV::Center,
        bold: true,
    }));

    for (i, (col, label, val)) in rows.iter().enumerate() {
        let ry = ty + 30.0 + i as f32 * 17.5;
        scene.push(DrawCommand::FillCircle {
            center: Point::new(tx + 13.0, ry),
            radius: 3.3,
            color: *col,
        });
        scene.push(DrawCommand::Text(TextCmd {
            content: label.clone(),
            position: Point::new(tx + 21.0, ry),
            color: palette.muted,
            size: 10.5,
            align_x: TextAlignH::Left,
            align_y: TextAlignV::Center,
            bold: false,
        }));
        scene.push(DrawCommand::Text(TextCmd {
            content: val.clone(),
            position: Point::new(tx + card_w - 10.0, ry),
            color: palette.text,
            size: 10.5,
            align_x: TextAlignH::Right,
            align_y: TextAlignV::Center,
            bold: true,
        }));
    }
}

fn draw_reset_zoom_pill(scene: &mut ChartScene, palette: ChartThemePalette) {
    let label = "Reset Zoom";
    let w = estimate_text_width(label, 10.0) + 16.0;
    let h = 20.0;
    let rect = Rect::new((scene.size.width - w - 8.0).max(4.0), 6.0, w, h);
    scene.push(DrawCommand::FillRect {
        rect,
        color: palette.pill_bg,
        radius: 10.0,
    });
    scene.push(DrawCommand::StrokeRect {
        rect,
        stroke: StrokeStyle::solid(palette.pill_border, 1.0),
        radius: 10.0,
    });
    scene.push(DrawCommand::Text(TextCmd {
        content: label.to_string(),
        position: Point::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5),
        color: palette.text,
        size: 10.0,
        align_x: TextAlignH::Center,
        align_y: TextAlignV::Center,
        bold: false,
    }));
    scene.reset_zoom_rect = Some(rect);
}

/// Builds a curve command sequence (`MoveTo` + `LineTo`/`CubicTo`) for a contiguous polyline segment.
pub(crate) fn build_curve_commands(
    pts: &[Point],
    mode: CurveMode,
    clamp_y_min: f32,
    clamp_y_max: f32,
) -> Vec<PathCmd> {
    if pts.is_empty() {
        return Vec::new();
    }
    let cap = match mode {
        CurveMode::StepAfter | CurveMode::StepBefore => pts.len().saturating_mul(2),
        _ => pts.len(),
    };
    let mut cmds = Vec::with_capacity(cap);
    cmds.push(PathCmd::MoveTo(pts[0]));
    if pts.len() == 1 {
        return cmds;
    }
    match mode {
        CurveMode::Smooth if pts.len() > 2 => {
            for i in 0..pts.len() - 1 {
                let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
                let p1 = pts[i];
                let p2 = pts[i + 1];
                let p3 = if i + 2 < pts.len() { pts[i + 2] } else { p2 };
                let c1 = Point::new(
                    p1.x + (p2.x - p0.x) / 6.0,
                    safe_clamp_f32(p1.y + (p2.y - p0.y) / 6.0, clamp_y_min, clamp_y_max),
                );
                let c2 = Point::new(
                    p2.x - (p3.x - p1.x) / 6.0,
                    safe_clamp_f32(p2.y - (p3.y - p1.y) / 6.0, clamp_y_min, clamp_y_max),
                );
                cmds.push(PathCmd::CubicTo { c1, c2, to: p2 });
            }
        }
        CurveMode::StepAfter => {
            for w in pts.windows(2) {
                cmds.push(PathCmd::LineTo(Point::new(w[1].x, w[0].y)));
                cmds.push(PathCmd::LineTo(w[1]));
            }
        }
        CurveMode::StepBefore => {
            for w in pts.windows(2) {
                cmds.push(PathCmd::LineTo(Point::new(w[0].x, w[1].y)));
                cmds.push(PathCmd::LineTo(w[1]));
            }
        }
        _ => {
            for &p in &pts[1..] {
                cmds.push(PathCmd::LineTo(p));
            }
        }
    }
    cmds
}

/// Pushes a bar rectangle directly as `FillRect` when square (`radius <= 0.1`), avoiding a
/// per-bar `Vec<PathCmd>` heap allocation, or as a capped `FillPath` when rounded.
pub(crate) fn push_bar_rect(
    scene: &mut ChartScene,
    rect: Rect,
    radius: f32,
    cap: BarCapSide,
    color: ChartColor,
) {
    let base_r = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    let r = base_r
        .min(rect.width.max(0.0) * 0.5)
        .min(rect.height.max(0.0) * 0.5);
    if r <= 0.1 {
        scene.push(DrawCommand::FillRect {
            rect,
            color,
            radius: 0.0,
        });
    } else {
        scene.push(DrawCommand::FillPath {
            commands: rounded_bar_path(rect, r, cap),
            color,
        });
    }
}

/// Builds a rounded rectangle path with rounding on the outer cap edge of a bar.
pub(crate) fn rounded_bar_path(rect: Rect, radius: f32, cap: BarCapSide) -> Vec<PathCmd> {
    let base_r = if radius.is_finite() {
        radius.max(0.0)
    } else {
        0.0
    };
    let r = base_r
        .min(rect.width.max(0.0) * 0.5)
        .min(rect.height.max(0.0) * 0.5);
    if r <= 0.1 {
        return vec![
            PathCmd::MoveTo(Point::new(rect.x, rect.y)),
            PathCmd::LineTo(Point::new(rect.right(), rect.y)),
            PathCmd::LineTo(Point::new(rect.right(), rect.bottom())),
            PathCmd::LineTo(Point::new(rect.x, rect.bottom())),
            PathCmd::Close,
        ];
    }
    let tl = if matches!(cap, BarCapSide::Top | BarCapSide::Left) {
        r
    } else {
        0.0
    };
    let tr = if matches!(cap, BarCapSide::Top | BarCapSide::Right) {
        r
    } else {
        0.0
    };
    let br = if matches!(cap, BarCapSide::Bottom | BarCapSide::Right) {
        r
    } else {
        0.0
    };
    let bl = if matches!(cap, BarCapSide::Bottom | BarCapSide::Left) {
        r
    } else {
        0.0
    };

    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right();
    let y1 = rect.bottom();

    let mut cmds = Vec::with_capacity(8);
    cmds.push(PathCmd::MoveTo(Point::new(x0 + tl, y0)));
    cmds.push(PathCmd::LineTo(Point::new(x1 - tr, y0)));
    if tr > 0.0 {
        cmds.push(PathCmd::CubicTo {
            c1: Point::new(x1, y0),
            c2: Point::new(x1, y0),
            to: Point::new(x1, y0 + tr),
        });
    }
    cmds.push(PathCmd::LineTo(Point::new(x1, y1 - br)));
    if br > 0.0 {
        cmds.push(PathCmd::CubicTo {
            c1: Point::new(x1, y1),
            c2: Point::new(x1, y1),
            to: Point::new(x1 - br, y1),
        });
    }
    cmds.push(PathCmd::LineTo(Point::new(x0 + bl, y1)));
    if bl > 0.0 {
        cmds.push(PathCmd::CubicTo {
            c1: Point::new(x0, y1),
            c2: Point::new(x0, y1),
            to: Point::new(x0, y1 - bl),
        });
    }
    cmds.push(PathCmd::LineTo(Point::new(x0, y0 + tl)));
    if tl > 0.0 {
        cmds.push(PathCmd::CubicTo {
            c1: Point::new(x0, y0),
            c2: Point::new(x0, y0),
            to: Point::new(x0 + tl, y0),
        });
    }
    cmds.push(PathCmd::Close);
    cmds
}
