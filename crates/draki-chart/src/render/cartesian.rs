//! Cartesian chart renderer: Line, Area (standard/stacked/percent), Bar (grouped/stacked/
//! percent/horizontal/negative), Combo (dual Y-axis), Sparkline, Reference Lines & Bands,
//! Data Labels, Zoom/Pan, Crosshair, and Hover/Click Hit-Testing.

use std::borrow::Cow;

use crate::render::{
    BarCapSide, LegendEntry, LegendInsets, RenderContext, build_curve_commands, draw_empty_state,
    draw_legend, draw_tooltip, measure_legend, push_bar_rect,
};
use crate::scale::{NumericScale, safe_clamp_f32};
use crate::scene::{
    ChartScene, ChartThemePalette, DrawCommand, PathCmd, Point, Rect, StrokeStyle, TextAlignH,
    TextAlignV, TextCmd, estimate_text_width,
};
use crate::spec::{
    AxisScale, AxisSide, ChartClickEvent, ChartKind, ChartSpec, RefAxis, SeriesKind, StackingMode,
    ValueFormat, ValueNotation,
};

struct CartesianContext<'a> {
    spec: &'a ChartSpec,
    cursor: Option<Point>,
    values: &'a [Cow<'a, [f32]>],
    visible_indices: Vec<usize>,
    palette: ChartThemePalette,
    is_dark: bool,
    progress: f32,
    settled: bool,
    plot: Rect,
    vis_start: usize,
    vis_end: usize,
    x_step: f32,
    left_scale: NumericScale,
    left_linear_inv_span: Option<f64>,
    right_scale: Option<NumericScale>,
    right_linear_inv_span: Option<f64>,
    has_bars: bool,
    percent_mode: bool,
}

pub(crate) fn render_cartesian(rctx: &RenderContext<'_>, scene: &mut ChartScene) {
    let spec = rctx.spec;
    let state = rctx.state;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;

    let is_spark = spec.kind == ChartKind::Sparkline;
    let n_points = values.iter().map(|v| v.len()).max().unwrap_or(0);
    if n_points == 0 {
        if !is_spark {
            draw_empty_state(scene, palette, spec.empty_text.as_deref());
        }
        return;
    }

    let legend_entries: Vec<LegendEntry<'_>> = if spec.show_legend && !is_spark {
        spec.series
            .iter()
            .enumerate()
            .map(|(i, s)| LegendEntry {
                series_index: i,
                label: Cow::Borrowed(s.label.as_str()),
                color: s.resolved_color(is_dark),
                hidden: state.is_series_hidden(i),
            })
            .collect()
    } else {
        Vec::new()
    };

    let visible_indices: Vec<usize> = (0..spec.series.len())
        .filter(|&i| !state.is_series_hidden(i))
        .collect();

    let legend_insets = if spec.show_legend && !is_spark {
        measure_legend(&legend_entries, spec.legend_position, scene.size)
    } else {
        Default::default()
    };

    if visible_indices.is_empty() {
        if spec.show_legend && !is_spark {
            draw_legend(scene, legend_entries, spec.legend_position, palette, 16.0);
        }
        draw_empty_state(
            scene,
            palette,
            Some("All series hidden (click legend to show)"),
        );
        return;
    }

    if spec.horizontal && spec.kind == ChartKind::Bar {
        render_horizontal_bar(rctx, &visible_indices, legend_entries, legend_insets, scene);
        return;
    }

    // Zoom window slicing over X indices using sanitized `[0.0, 1.0]` zoom bounds.
    let (vis_start, vis_end) = if spec.zoomable && n_points > 2 {
        let (z_lo, z_hi) = state.sanitized_zoom_range();
        let s = (z_lo * (n_points - 1) as f32).floor().max(0.0) as usize;
        let e = (z_hi * (n_points - 1) as f32).ceil().max(0.0) as usize;
        let s = s.min(n_points - 2);
        let e = e.max(s + 1).min(n_points - 1);
        (s, e)
    } else {
        (0, n_points - 1)
    };

    let has_right_axis = !is_spark && spec.has_right_axis();
    let percent_mode = spec.stacking == StackingMode::Percent
        && matches!(spec.kind, ChartKind::Bar | ChartKind::Area);

    let (left_min, left_max) = compute_axis_bounds(
        spec,
        values,
        &visible_indices,
        AxisSide::Left,
        vis_start,
        vis_end,
        percent_mode,
    );
    let include_zero_left = matches!(
        spec.kind,
        ChartKind::Bar | ChartKind::Area | ChartKind::Combo
    ) || spec.stacking != StackingMode::None
        || (spec.y_axis.min.is_none() && left_min >= 0.0 && !is_spark);

    let left_scale = if percent_mode {
        NumericScale::from_range(
            0.0,
            100.0,
            5,
            true,
            spec.y_axis.scale,
            Some(0.0),
            Some(100.0),
        )
    } else {
        NumericScale::from_range(
            left_min,
            left_max,
            spec.y_axis.tick_count,
            include_zero_left,
            spec.y_axis.scale,
            spec.y_axis.min,
            spec.y_axis.max,
        )
    };

    let right_scale = if has_right_axis {
        let right_spec = spec.effective_right_axis_ref();
        let (rmin, rmax) = compute_axis_bounds(
            spec,
            values,
            &visible_indices,
            AxisSide::Right,
            vis_start,
            vis_end,
            false,
        );
        Some(NumericScale::from_range(
            rmin,
            rmax,
            right_spec.tick_count,
            right_spec.min.is_none() && rmin >= 0.0,
            right_spec.scale,
            right_spec.min,
            right_spec.max,
        ))
    } else {
        None
    };

    let y_fmt: Cow<'_, ValueFormat> = if percent_mode {
        Cow::Owned(ValueFormat {
            notation: ValueNotation::Percent,
            decimals: Some(0),
            ..ValueFormat::default()
        })
    } else {
        Cow::Borrowed(&spec.y_axis.format)
    };

    let show_y_labels = !is_spark && spec.show_axes && spec.y_axis.show;
    let show_x_labels = !is_spark && spec.show_axes && spec.x_axis.show;

    let left_tick_labels: Vec<String> = if show_y_labels {
        left_scale.ticks.iter().map(|&t| y_fmt.format(t)).collect()
    } else {
        Vec::new()
    };

    let left_tick_w = if show_y_labels {
        left_tick_labels
            .iter()
            .map(|lbl| estimate_text_width(lbl, 10.0))
            .fold(28.0_f32, f32::max)
            .clamp(30.0, 76.0)
            + 12.0
            + if spec.y_axis.title.is_some() {
                14.0
            } else {
                0.0
            }
    } else if is_spark {
        3.0
    } else {
        12.0
    };

    let right_tick_labels: Vec<String> = if let Some(ref rscale) = right_scale
        && show_y_labels
    {
        let right_spec = spec.effective_right_axis_ref();
        rscale
            .ticks
            .iter()
            .map(|&t| right_spec.format.format(t))
            .collect()
    } else {
        Vec::new()
    };

    let right_tick_w = if !right_tick_labels.is_empty() {
        right_tick_labels
            .iter()
            .map(|lbl| estimate_text_width(lbl, 10.0))
            .fold(28.0_f32, f32::max)
            .clamp(30.0, 72.0)
            + 14.0
    } else if is_spark {
        3.0
    } else {
        14.0
    };

    let pad_l = left_tick_w + legend_insets.left;
    let pad_r = right_tick_w + legend_insets.right;
    let pad_t = if is_spark {
        4.0
    } else {
        12.0 + legend_insets.top
            + if spec.y_axis.title.is_some() {
                12.0
            } else {
                0.0
            }
    };
    let pad_b = if is_spark {
        4.0
    } else {
        let axis_h = if show_x_labels { 24.0 } else { 10.0 };
        let title_h = if spec.x_axis.title.is_some() {
            16.0
        } else {
            0.0
        };
        axis_h + title_h + legend_insets.bottom
    };

    let plot = Rect::new(
        pad_l,
        pad_t,
        (scene.size.width - pad_l - pad_r).max(16.0),
        (scene.size.height - pad_t - pad_b).max(16.0),
    );
    scene.plot_rect = Some(plot);

    let has_bars = visible_indices
        .iter()
        .any(|&i| spec.series[i].resolved_kind(spec.kind) == SeriesKind::Bar);
    let has_lines = visible_indices.iter().any(|&i| {
        matches!(
            spec.series[i].resolved_kind(spec.kind),
            SeriesKind::Line | SeriesKind::Area
        )
    });

    let est_bars = if has_bars {
        visible_indices.len() * ((vis_end - vis_start) + 1)
    } else {
        0
    };
    scene
        .commands
        .reserve(left_scale.ticks.len() * 2 + legend_entries.len() * 2 + est_bars + 32);

    let vis_count = (vis_end - vis_start) + 1;
    let x_step = if has_bars {
        plot.width / vis_count.max(1) as f32
    } else if vis_count <= 1 {
        0.0
    } else {
        plot.width / (vis_count - 1) as f32
    };
    let left_linear_inv_span = linear_inv_span(&left_scale);
    let right_linear_inv_span = right_scale.as_ref().and_then(linear_inv_span);

    let ctx = CartesianContext {
        spec,
        cursor: rctx.cursor,
        values,
        visible_indices,
        palette,
        is_dark,
        progress,
        settled: (progress - 1.0).abs() < 1e-6,
        plot,
        vis_start,
        vis_end,
        x_step,
        left_scale,
        left_linear_inv_span,
        right_scale,
        right_linear_inv_span,
        has_bars,
        percent_mode,
    };

    // 1. Gridlines, Y-axis ticks & zero baseline.
    draw_cartesian_grid_and_axes(
        &ctx,
        left_tick_labels,
        right_tick_labels,
        is_spark,
        show_y_labels,
        show_x_labels,
        scene,
    );

    // 2. Reference bands (behind series).
    draw_reference_bands(&ctx, scene);

    // 3. Legend (outside plot clip so it's always crisp and clickable).
    if spec.show_legend && !is_spark {
        draw_legend(scene, legend_entries, spec.legend_position, palette, pad_l);
    }

    // 4. Hover index calculation (independent of tooltip visibility so clicks still resolve).
    let hover_info = compute_hover(&ctx);
    let hover_visual = if spec.show_tooltip {
        hover_info.map(|(hi, _)| hi)
    } else {
        None
    };

    // 5. Series rendering clipped to plot bounds (with generous vertical margin for stroke caps).
    scene.push(DrawCommand::PushClip(Rect::new(
        plot.x - 2.0,
        plot.y - 6.0,
        plot.width + 4.0,
        plot.height + 12.0,
    )));
    if has_bars {
        draw_bar_series(&ctx, hover_visual, &y_fmt, scene);
    }
    if has_lines {
        draw_line_and_area_series(&ctx, &y_fmt, is_spark, scene);
    }
    draw_reference_lines(&ctx, scene);
    scene.push(DrawCommand::PopClip);

    // 6. Crosshair, active highlight rings, click hit target, and floating tooltip.
    if let Some((hi, cursor_pos)) = hover_info {
        draw_cartesian_hover(&ctx, hi, cursor_pos, &y_fmt, scene);
    }
}

fn compute_axis_bounds(
    spec: &ChartSpec,
    values: &[Cow<'_, [f32]>],
    visible_indices: &[usize],
    side: AxisSide,
    vis_start: usize,
    vis_end: usize,
    percent_mode: bool,
) -> (f32, f32) {
    if percent_mode {
        return (0.0, 100.0);
    }
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;

    let stacked = spec.stacking == StackingMode::Stacked && side == AxisSide::Left;
    if stacked {
        for pi in vis_start..=vis_end {
            let mut pos_sum = 0.0_f64;
            let mut neg_sum = 0.0_f64;
            let mut any = false;
            for &si in visible_indices {
                let s = &spec.series[si];
                if s.y_axis != side {
                    continue;
                }
                if let Some(&v) = values[si].get(pi)
                    && v.is_finite()
                {
                    any = true;
                    if v >= 0.0 {
                        pos_sum += f64::from(v);
                    } else {
                        neg_sum += f64::from(v);
                    }
                }
            }
            if any {
                let neg_f = (neg_sum as f32).clamp(f32::MIN, 0.0);
                let pos_f = (pos_sum as f32).clamp(0.0, f32::MAX);
                min_v = min_v.min(neg_f);
                max_v = max_v.max(pos_f);
            }
        }
    } else {
        for &si in visible_indices {
            if spec.series[si].y_axis != side {
                continue;
            }
            for pi in vis_start..=vis_end {
                if let Some(&v) = values[si].get(pi)
                    && v.is_finite()
                {
                    min_v = min_v.min(v);
                    max_v = max_v.max(v);
                }
            }
        }
    }

    // Include reference lines/bands in domain so annotations never clip off-screen.
    let target_ref = if side == AxisSide::Left {
        RefAxis::Y
    } else {
        RefAxis::YRight
    };
    for rl in &spec.reference_lines {
        if rl.axis == target_ref && rl.value.is_finite() {
            min_v = min_v.min(rl.value);
            max_v = max_v.max(rl.value);
        }
    }
    for rb in &spec.reference_bands {
        if rb.axis == target_ref && rb.from.is_finite() && rb.to.is_finite() {
            min_v = min_v.min(rb.from).min(rb.to);
            max_v = max_v.max(rb.from).max(rb.to);
        }
    }

    if !min_v.is_finite() || !max_v.is_finite() {
        (0.0, 10.0)
    } else {
        (min_v, max_v)
    }
}

impl<'a> CartesianContext<'a> {
    #[inline]
    fn visible_count(&self) -> usize {
        (self.vis_end - self.vis_start) + 1
    }

    #[inline]
    fn x_for(&self, index: usize) -> f32 {
        let rel = index.saturating_sub(self.vis_start) as f32;
        if self.has_bars {
            self.plot.x + (rel + 0.5) * self.x_step
        } else if self.vis_end == self.vis_start {
            self.plot.x + self.plot.width * 0.5
        } else {
            self.plot.x + rel * self.x_step
        }
    }

    #[inline]
    fn scale_for(&self, side: AxisSide) -> &NumericScale {
        if side == AxisSide::Right
            && let Some(ref rs) = self.right_scale
        {
            return rs;
        }
        &self.left_scale
    }

    #[inline]
    fn y_for_raw(&self, v: f32, side: AxisSide) -> f32 {
        let (scale, inv_span) = if side == AxisSide::Right
            && let Some(ref rs) = self.right_scale
        {
            (rs, self.right_linear_inv_span)
        } else {
            (&self.left_scale, self.left_linear_inv_span)
        };
        let norm = if let Some(inv) = inv_span
            && v.is_finite()
        {
            let n = (f64::from(v) - f64::from(scale.min)) * inv;
            if n.is_finite() { n as f32 } else { 0.0 }
        } else {
            scale.normalize(v)
        };
        self.plot.y + self.plot.height * (1.0 - safe_clamp_f32(norm, -0.05, 1.05))
    }

    #[inline]
    fn y_for_animated(&self, v: f32, side: AxisSide) -> f32 {
        if self.settled || !v.is_finite() {
            return self.y_for_raw(v, side);
        }
        let scale = self.scale_for(side);
        let base = scale.baseline();
        let animated_v =
            f64::from(base) + (f64::from(v) - f64::from(base)) * f64::from(self.progress);
        if animated_v.is_finite() {
            self.y_for_raw(animated_v as f32, side)
        } else {
            self.y_for_raw(v, side)
        }
    }

    #[inline]
    fn baseline_y(&self, side: AxisSide) -> f32 {
        let scale = self.scale_for(side);
        self.y_for_raw(scale.baseline(), side)
    }
}

/// Bounds X-axis label width estimation to at most 64 evenly sampled labels so
/// 120Hz hover/pan frames stay O(1) even on 100k+ point series.
fn sample_max_label_width(labels: &[String], vis_start: usize, count: usize) -> f32 {
    const MAX_SAMPLES: usize = 64;
    let slice_len = labels.len().saturating_sub(vis_start).min(count);
    if slice_len == 0 {
        return 44.0;
    }
    let mut max_w = 44.0_f32;
    if slice_len <= MAX_SAMPLES {
        for lbl in &labels[vis_start..vis_start + slice_len] {
            max_w = max_w.max(estimate_text_width(lbl, 10.0) + 14.0);
        }
        return max_w;
    }
    let last = slice_len - 1;
    let denom = MAX_SAMPLES - 1;
    for i in 0..MAX_SAMPLES {
        let offset = (i * last) / denom;
        max_w = max_w.max(estimate_text_width(&labels[vis_start + offset], 10.0) + 14.0);
    }
    max_w
}

#[inline]
fn linear_inv_span(scale: &NumericScale) -> Option<f64> {
    if scale.scale != AxisScale::Linear || !scale.min.is_finite() || !scale.max.is_finite() {
        return None;
    }
    let span = f64::from(scale.max) - f64::from(scale.min);
    if span.abs() < 1e-9 || !span.is_finite() {
        None
    } else {
        Some(1.0 / span)
    }
}

#[inline]
fn rect_distance_sq(rect: Rect, pt: Point) -> f32 {
    let dx = if pt.x < rect.x {
        rect.x - pt.x
    } else if pt.x > rect.right() {
        pt.x - rect.right()
    } else {
        0.0
    };
    let dy = if pt.y < rect.y {
        rect.y - pt.y
    } else if pt.y > rect.bottom() {
        pt.y - rect.bottom()
    } else {
        0.0
    };
    dx * dx + dy * dy
}

#[inline]
fn find_outer_stacked_series(
    values: &[Cow<'_, [f32]>],
    indices: &[usize],
    point_idx: usize,
) -> (Option<usize>, Option<usize>) {
    let mut last_pos = None;
    let mut last_zero = None;
    let mut last_neg = None;
    for &si in indices {
        if let Some(&v) = values[si].get(point_idx)
            && v.is_finite()
        {
            if v > 0.0 {
                last_pos = Some(si);
            } else if v < 0.0 {
                last_neg = Some(si);
            } else {
                last_zero = Some(si);
            }
        }
    }
    (last_pos.or(last_zero), last_neg)
}

fn draw_cartesian_grid_and_axes(
    ctx: &CartesianContext<'_>,
    left_tick_labels: Vec<String>,
    right_tick_labels: Vec<String>,
    is_spark: bool,
    show_y_labels: bool,
    show_x_labels: bool,
    scene: &mut ChartScene,
) {
    if is_spark {
        return;
    }

    let show_h_grid = ctx.spec.show_grid && ctx.spec.y_axis.show_grid;
    let mut left_labels_iter = left_tick_labels.into_iter();
    for &tick in &ctx.left_scale.ticks {
        let gy = ctx.y_for_raw(tick, AxisSide::Left);
        if show_h_grid {
            let is_zero = tick.abs() < 1e-4 && ctx.left_scale.crosses_zero();
            scene.push(DrawCommand::Line {
                from: Point::new(ctx.plot.x, gy),
                to: Point::new(ctx.plot.right(), gy),
                stroke: StrokeStyle::solid(
                    if is_zero {
                        ctx.palette.zero_line
                    } else {
                        ctx.palette.grid
                    },
                    if is_zero { 1.2 } else { 1.0 },
                ),
            });
        }
        if show_y_labels && let Some(content) = left_labels_iter.next() {
            scene.push(DrawCommand::Text(TextCmd {
                content,
                position: Point::new(ctx.plot.x - 7.0, gy),
                color: ctx.palette.muted,
                size: 10.0,
                align_x: TextAlignH::Right,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    // Explicit zero baseline if crossing zero and zero wasn't an exact tick.
    if ctx.left_scale.crosses_zero() {
        let zy = ctx.y_for_raw(0.0, AxisSide::Left);
        scene.push(DrawCommand::Line {
            from: Point::new(ctx.plot.x, zy),
            to: Point::new(ctx.plot.right(), zy),
            stroke: StrokeStyle::solid(ctx.palette.zero_line, 1.2),
        });
    }

    // Secondary right Y-axis labels.
    if let Some(ref rscale) = ctx.right_scale
        && show_y_labels
    {
        for (&tick, content) in rscale.ticks.iter().zip(right_tick_labels) {
            let gy = ctx.y_for_raw(tick, AxisSide::Right);
            scene.push(DrawCommand::Text(TextCmd {
                content,
                position: Point::new(ctx.plot.right() + 7.0, gy),
                color: ctx.palette.muted,
                size: 10.0,
                align_x: TextAlignH::Left,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    // Optional Y-axis title above the left axis top.
    if let Some(ref title) = ctx.spec.y_axis.title
        && show_y_labels
    {
        scene.push(DrawCommand::Text(TextCmd {
            content: title.clone(),
            position: Point::new(ctx.plot.x, (ctx.plot.y - 11.0).max(6.0)),
            color: ctx.palette.muted,
            size: 10.0,
            align_x: TextAlignH::Left,
            align_y: TextAlignV::Center,
            bold: true,
        }));
    }

    // X-axis labels + optional vertical gridlines.
    let count = ctx.visible_count();
    let max_lbl_w = sample_max_label_width(&ctx.spec.labels, ctx.vis_start, count);
    let step = ((count as f32 * max_lbl_w) / ctx.plot.width.max(1.0))
        .ceil()
        .max(1.0) as usize;

    for idx in ctx.vis_start..=ctx.vis_end {
        let rel = idx - ctx.vis_start;
        let show_tick = rel.is_multiple_of(step) || idx == ctx.vis_end;
        if !show_tick {
            continue;
        }
        let x = ctx.x_for(idx);
        if ctx.spec.show_grid && ctx.spec.x_axis.show_grid {
            scene.push(DrawCommand::Line {
                from: Point::new(x, ctx.plot.y),
                to: Point::new(x, ctx.plot.bottom()),
                stroke: StrokeStyle::solid(ctx.palette.grid, 1.0),
            });
        }
        if show_x_labels && let Some(lbl) = ctx.spec.labels.get(idx) {
            scene.push(DrawCommand::Text(TextCmd {
                content: lbl.clone(),
                position: Point::new(x, ctx.plot.bottom() + 12.0),
                color: ctx.palette.muted,
                size: 10.0,
                align_x: TextAlignH::Center,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    // Optional X-axis title.
    if let Some(ref title) = ctx.spec.x_axis.title
        && show_x_labels
    {
        scene.push(DrawCommand::Text(TextCmd {
            content: title.clone(),
            position: Point::new(ctx.plot.x + ctx.plot.width * 0.5, ctx.plot.bottom() + 26.0),
            color: ctx.palette.muted,
            size: 10.5,
            align_x: TextAlignH::Center,
            align_y: TextAlignV::Center,
            bold: true,
        }));
    }
}

fn draw_reference_bands(ctx: &CartesianContext<'_>, scene: &mut ChartScene) {
    for band in &ctx.spec.reference_bands {
        if !band.from.is_finite() || !band.to.is_finite() {
            continue;
        }
        let col = if ctx.is_dark {
            band.dark_color
        } else {
            band.color
        };
        let rect = match band.axis {
            RefAxis::Y | RefAxis::YRight => {
                let side = if band.axis == RefAxis::YRight {
                    AxisSide::Right
                } else {
                    AxisSide::Left
                };
                let y1 = safe_clamp_f32(
                    ctx.y_for_raw(band.from, side),
                    ctx.plot.y,
                    ctx.plot.bottom(),
                );
                let y2 =
                    safe_clamp_f32(ctx.y_for_raw(band.to, side), ctx.plot.y, ctx.plot.bottom());
                Rect::new(ctx.plot.x, y1.min(y2), ctx.plot.width, (y2 - y1).abs())
            }
            RefAxis::X => {
                let idx1 = (band.from.clamp(0.0, ctx.vis_end as f32).round()) as usize;
                let idx2 = (band.to.clamp(0.0, ctx.vis_end as f32).round()) as usize;
                let x1 = safe_clamp_f32(ctx.x_for(idx1), ctx.plot.x, ctx.plot.right());
                let x2 = safe_clamp_f32(ctx.x_for(idx2), ctx.plot.x, ctx.plot.right());
                Rect::new(x1.min(x2), ctx.plot.y, (x2 - x1).abs(), ctx.plot.height)
            }
        };
        if rect.width > 0.5 && rect.height > 0.5 {
            scene.push(DrawCommand::FillRect {
                rect,
                color: col.scale_alpha(0.14),
                radius: 0.0,
            });
            if let Some(ref lbl) = band.label {
                scene.push(DrawCommand::Text(TextCmd {
                    content: lbl.clone(),
                    position: Point::new(rect.right() - 6.0, rect.y + 10.0),
                    color: col,
                    size: 9.5,
                    align_x: TextAlignH::Right,
                    align_y: TextAlignV::Center,
                    bold: false,
                }));
            }
        }
    }
}

fn draw_reference_lines(ctx: &CartesianContext<'_>, scene: &mut ChartScene) {
    for rl in &ctx.spec.reference_lines {
        if !rl.value.is_finite() {
            continue;
        }
        let col = if ctx.is_dark { rl.dark_color } else { rl.color };
        let stroke = if rl.dashed {
            StrokeStyle::dashed(col, 1.25, 5.0, 4.0)
        } else {
            StrokeStyle::solid(col, 1.25)
        };
        match rl.axis {
            RefAxis::Y | RefAxis::YRight => {
                let side = if rl.axis == RefAxis::YRight {
                    AxisSide::Right
                } else {
                    AxisSide::Left
                };
                let y = ctx.y_for_raw(rl.value, side);
                if y < ctx.plot.y - 2.0 || y > ctx.plot.bottom() + 2.0 {
                    continue;
                }
                scene.push(DrawCommand::Line {
                    from: Point::new(ctx.plot.x, y),
                    to: Point::new(ctx.plot.right(), y),
                    stroke,
                });
                if let Some(ref lbl) = rl.label {
                    scene.push(DrawCommand::Text(TextCmd {
                        content: lbl.clone(),
                        position: Point::new(
                            ctx.plot.right() - 4.0,
                            (y - 7.0).max(ctx.plot.y + 6.0),
                        ),
                        color: col,
                        size: 9.5,
                        align_x: TextAlignH::Right,
                        align_y: TextAlignV::Center,
                        bold: true,
                    }));
                }
            }
            RefAxis::X => {
                let rounded = rl.value.round();
                if rounded < ctx.vis_start as f32 || rounded > ctx.vis_end as f32 {
                    continue;
                }
                let idx = rounded as usize;
                let x = ctx.x_for(idx);
                scene.push(DrawCommand::Line {
                    from: Point::new(x, ctx.plot.y),
                    to: Point::new(x, ctx.plot.bottom()),
                    stroke,
                });
                if let Some(ref lbl) = rl.label {
                    scene.push(DrawCommand::Text(TextCmd {
                        content: lbl.clone(),
                        position: Point::new(x + 4.0, ctx.plot.y + 9.0),
                        color: col,
                        size: 9.5,
                        align_x: TextAlignH::Left,
                        align_y: TextAlignV::Center,
                        bold: true,
                    }));
                }
            }
        }
    }
}

fn draw_bar_series(
    ctx: &CartesianContext<'_>,
    hover_idx: Option<usize>,
    y_fmt: &ValueFormat,
    scene: &mut ChartScene,
) {
    let bar_indices: Vec<usize> = ctx
        .visible_indices
        .iter()
        .copied()
        .filter(|&i| ctx.spec.series[i].resolved_kind(ctx.spec.kind) == SeriesKind::Bar)
        .collect();
    if bar_indices.is_empty() {
        return;
    }

    let bar_radius = if ctx.spec.bar_radius.is_finite() {
        ctx.spec.bar_radius.max(0.0)
    } else {
        0.0
    };
    let count = ctx.visible_count().max(1);
    let slot_w = ctx.plot.width / count as f32;
    let group_w = (slot_w * 0.72).max(4.0);
    let stacked = ctx.spec.stacking != StackingMode::None;

    if stacked {
        let bar_w = group_w.clamp(4.0, 48.0);
        for idx in ctx.vis_start..=ctx.vis_end {
            let total_abs: f32 = if ctx.percent_mode {
                bar_indices
                    .iter()
                    .filter_map(|&si| ctx.values[si].get(idx).copied())
                    .filter(|v| v.is_finite())
                    .map(f32::abs)
                    .sum::<f32>()
                    .max(1e-6)
            } else {
                1.0
            };
            let (last_pos_si, last_neg_si) =
                find_outer_stacked_series(ctx.values, &bar_indices, idx);
            let mut pos_acc = 0.0_f32;
            let mut neg_acc = 0.0_f32;
            let x = ctx.x_for(idx) - bar_w * 0.5;

            for &si in &bar_indices {
                let raw = ctx.values[si].get(idx).copied().unwrap_or(f32::NAN);
                if !raw.is_finite() {
                    continue;
                }
                let val = if ctx.percent_mode {
                    (raw / total_abs) * 100.0
                } else {
                    raw
                };
                let (v0, v1) = if val >= 0.0 {
                    let s0 = pos_acc;
                    pos_acc += val;
                    (s0, pos_acc)
                } else {
                    let s0 = neg_acc;
                    neg_acc += val;
                    (neg_acc, s0)
                };
                let y_top = ctx.y_for_animated(v1, AxisSide::Left);
                let y_bot = ctx.y_for_animated(v0, AxisSide::Left);
                let h = (y_bot - y_top).abs().max(1.0);
                let rect = Rect::new(x, y_top.min(y_bot), bar_w, h);
                let base_col = ctx.spec.series[si].resolved_color(ctx.is_dark);
                let col = if hover_idx == Some(idx) {
                    base_col
                } else {
                    base_col.scale_alpha(0.88)
                };
                let is_outer = if val >= 0.0 {
                    last_pos_si == Some(si)
                } else {
                    last_neg_si == Some(si)
                };
                let radius = if is_outer { bar_radius } else { 0.0 };
                let cap = if val >= 0.0 {
                    BarCapSide::Top
                } else {
                    BarCapSide::Bottom
                };
                push_bar_rect(scene, rect, radius, cap, col);
            }
        }
    } else {
        let s_count = bar_indices.len() as f32;
        let gap = if bar_indices.len() > 1 { 3.0 } else { 0.0 };
        let bar_w = ((group_w - gap * (s_count - 1.0)) / s_count).max(3.0);
        let total_w = bar_w * s_count + gap * (s_count - 1.0);

        for (bi, &si) in bar_indices.iter().enumerate() {
            let s = &ctx.spec.series[si];
            let base_col = s.resolved_color(ctx.is_dark);
            let zero_y = ctx.baseline_y(s.y_axis);

            for idx in ctx.vis_start..=ctx.vis_end {
                let raw = ctx.values[si].get(idx).copied().unwrap_or(f32::NAN);
                if !raw.is_finite() {
                    continue;
                }
                let gx = ctx.x_for(idx) - total_w * 0.5 + bi as f32 * (bar_w + gap);
                let val_y = ctx.y_for_animated(raw, s.y_axis);
                let top_y = val_y.min(zero_y);
                let h = (val_y - zero_y).abs().max(1.0);
                let rect = Rect::new(gx, top_y, bar_w, h);
                let col = if hover_idx == Some(idx) {
                    base_col
                } else {
                    base_col.scale_alpha(0.86)
                };
                let cap = if raw >= 0.0 {
                    BarCapSide::Top
                } else {
                    BarCapSide::Bottom
                };
                push_bar_rect(scene, rect, bar_radius, cap, col);

                if ctx.spec.show_values && h > 4.0 {
                    let ly = if raw >= 0.0 {
                        (top_y - 7.0).max(ctx.plot.y + 6.0)
                    } else {
                        (top_y + h + 8.0).min(ctx.plot.bottom() - 4.0)
                    };
                    scene.push(DrawCommand::Text(TextCmd {
                        content: y_fmt.format(raw),
                        position: Point::new(gx + bar_w * 0.5, ly),
                        color: ctx.palette.muted,
                        size: 9.5,
                        align_x: TextAlignH::Center,
                        align_y: TextAlignV::Center,
                        bold: false,
                    }));
                }
            }
        }
    }
}

fn draw_line_and_area_series(
    ctx: &CartesianContext<'_>,
    y_fmt: &ValueFormat,
    is_spark: bool,
    scene: &mut ChartScene,
) {
    let line_indices: Vec<usize> = ctx
        .visible_indices
        .iter()
        .copied()
        .filter(|&i| {
            matches!(
                ctx.spec.series[i].resolved_kind(ctx.spec.kind),
                SeriesKind::Line | SeriesKind::Area
            )
        })
        .collect();
    if line_indices.is_empty() {
        return;
    }

    let stacked_area = ctx.spec.stacking != StackingMode::None && ctx.spec.kind == ChartKind::Area;
    let count = ctx.visible_count();
    let mut prev_stack: Vec<f32> = if stacked_area {
        vec![0.0; count]
    } else {
        Vec::new()
    };

    // Precompute percent denominators when percent-stacked area is active.
    let totals: Vec<f32> = if stacked_area && ctx.percent_mode {
        (ctx.vis_start..=ctx.vis_end)
            .map(|idx| {
                line_indices
                    .iter()
                    .filter_map(|&si| ctx.values[si].get(idx).copied())
                    .filter(|v| v.is_finite())
                    .map(f32::abs)
                    .sum::<f32>()
                    .max(1e-6)
            })
            .collect()
    } else {
        Vec::new()
    };

    // Reusable segment scratch buffers shared across all series to avoid per-series allocations.
    let mut cur_top: Vec<Point> = Vec::with_capacity(count);
    let mut cur_bot: Vec<Point> = if stacked_area {
        Vec::with_capacity(count)
    } else {
        Vec::new()
    };
    let mut cur_meta: Vec<(usize, f32)> = Vec::new();

    for &si in &line_indices {
        let s = &ctx.spec.series[si];
        let col = s.resolved_color(ctx.is_dark);
        let stroke_w = if s.stroke_width.is_finite() && s.stroke_width >= 0.0 {
            s.stroke_width
        } else {
            2.0
        };
        let point_r = if s.point_radius.is_finite() && s.point_radius >= 0.5 {
            s.point_radius
        } else {
            3.5
        };
        let curve_mode = ctx.spec.effective_curve(s);
        let fill_area = s.fill_area || s.resolved_kind(ctx.spec.kind) == SeriesKind::Area;
        let baseline_y = ctx.baseline_y(s.y_axis);
        let need_bot = fill_area && stacked_area;
        let need_meta = (ctx.spec.show_values && !is_spark) || (is_spark && s.show_points);
        if need_meta && cur_meta.capacity() < count {
            cur_meta.reserve(count - cur_meta.len());
        }

        let mut spark_min: Option<(Point, f32)> = None;
        let mut spark_max: Option<(Point, f32)> = None;

        let flush_segment = |top_pts: &mut Vec<Point>,
                             bot_pts: &mut Vec<Point>,
                             meta: &mut Vec<(usize, f32)>,
                             spark_min: &mut Option<(Point, f32)>,
                             spark_max: &mut Option<(Point, f32)>,
                             scene: &mut ChartScene| {
            if top_pts.is_empty() {
                return;
            }
            let curve_cmds =
                build_curve_commands(top_pts, curve_mode, ctx.plot.y, ctx.plot.bottom());

            if fill_area && top_pts.len() >= 2 {
                let extra = if stacked_area { bot_pts.len() + 1 } else { 3 };
                let mut area_cmds = Vec::with_capacity(curve_cmds.len() + extra);
                area_cmds.extend_from_slice(&curve_cmds);
                if stacked_area {
                    for &bp in bot_pts.iter().rev() {
                        area_cmds.push(PathCmd::LineTo(bp));
                    }
                } else if let Some(last) = top_pts.last() {
                    area_cmds.push(PathCmd::LineTo(Point::new(last.x, baseline_y)));
                    area_cmds.push(PathCmd::LineTo(Point::new(top_pts[0].x, baseline_y)));
                }
                area_cmds.push(PathCmd::Close);
                scene.push(DrawCommand::FillPath {
                    commands: area_cmds,
                    color: col.scale_alpha(if stacked_area { 0.32 } else { 0.18 }),
                });
            }

            if top_pts.len() >= 2 {
                let stroke = if s.dashed {
                    StrokeStyle::dashed(col, stroke_w, 6.0, 4.0)
                } else {
                    StrokeStyle::solid(col, stroke_w)
                };
                scene.push(DrawCommand::StrokePath {
                    commands: curve_cmds,
                    stroke,
                });
            }

            if s.show_points || top_pts.len() == 1 {
                for &pt in top_pts.iter() {
                    scene.push(DrawCommand::FillCircle {
                        center: pt,
                        radius: point_r + 1.2,
                        color: ctx.palette.point_ring_bg,
                    });
                    scene.push(DrawCommand::FillCircle {
                        center: pt,
                        radius: point_r,
                        color: col,
                    });
                }
            }

            if ctx.spec.show_values && !is_spark {
                for (pt, &(_, raw)) in top_pts.iter().zip(meta.iter()) {
                    scene.push(DrawCommand::Text(TextCmd {
                        content: y_fmt.format(raw),
                        position: Point::new(pt.x, (pt.y - 10.0).max(ctx.plot.y + 6.0)),
                        color: ctx.palette.muted,
                        size: 9.5,
                        align_x: TextAlignH::Center,
                        align_y: TextAlignV::Center,
                        bold: false,
                    }));
                }
            }

            if is_spark && s.show_points {
                for (pt, &(_, raw)) in top_pts.iter().zip(meta.iter()) {
                    if spark_min.is_none_or(|(_, m)| raw < m) {
                        *spark_min = Some((*pt, raw));
                    }
                    if spark_max.is_none_or(|(_, m)| raw > m) {
                        *spark_max = Some((*pt, raw));
                    }
                }
            }

            top_pts.clear();
            bot_pts.clear();
            meta.clear();
        };

        cur_top.clear();
        cur_bot.clear();
        cur_meta.clear();

        // Split into contiguous finite segments unless `connect_nulls` is enabled.
        for idx in ctx.vis_start..=ctx.vis_end {
            let rel = idx - ctx.vis_start;
            let raw = ctx.values[si].get(idx).copied().unwrap_or(f32::NAN);
            if !raw.is_finite() {
                if !ctx.spec.connect_nulls && !cur_top.is_empty() {
                    flush_segment(
                        &mut cur_top,
                        &mut cur_bot,
                        &mut cur_meta,
                        &mut spark_min,
                        &mut spark_max,
                        scene,
                    );
                }
                continue;
            }
            let x = ctx.x_for(idx);
            let (top_val, bot_y) = if stacked_area {
                let v = if ctx.percent_mode {
                    (raw / totals[rel]) * 100.0
                } else {
                    raw
                };
                let b_val = prev_stack[rel];
                let t_val = b_val + v;
                prev_stack[rel] = t_val;
                (t_val, ctx.y_for_animated(b_val, s.y_axis))
            } else {
                (raw, baseline_y)
            };
            let ty = ctx.y_for_animated(top_val, s.y_axis);
            cur_top.push(Point::new(x, ty));
            if need_bot {
                cur_bot.push(Point::new(x, bot_y));
            }
            if need_meta {
                cur_meta.push((idx, raw));
            }
        }
        flush_segment(
            &mut cur_top,
            &mut cur_bot,
            &mut cur_meta,
            &mut spark_min,
            &mut spark_max,
            scene,
        );

        if is_spark && s.show_points {
            if let Some((pt, _)) = spark_min {
                scene.push(DrawCommand::FillCircle {
                    center: pt,
                    radius: 2.8,
                    color: col.scale_alpha(0.75),
                });
            }
            if let Some((pt, _)) = spark_max {
                scene.push(DrawCommand::FillCircle {
                    center: pt,
                    radius: 3.2,
                    color: col,
                });
            }
        }
    }
}

fn compute_hover(ctx: &CartesianContext<'_>) -> Option<(usize, Point)> {
    let pos = ctx.cursor?;
    if !pos.x.is_finite() || !pos.y.is_finite() || ctx.plot.width <= 0.0 {
        return None;
    }
    if pos.x < ctx.plot.x - 8.0
        || pos.x > ctx.plot.right() + 8.0
        || pos.y < ctx.plot.y - 6.0
        || pos.y > ctx.plot.bottom() + 6.0
    {
        return None;
    }
    let count = ctx.visible_count();
    let rel = if ctx.has_bars {
        (((pos.x - ctx.plot.x) / ctx.plot.width) * count as f32)
            .floor()
            .clamp(0.0, (count - 1) as f32) as usize
    } else if count <= 1 {
        0
    } else {
        (((pos.x - ctx.plot.x) / ctx.plot.width) * (count - 1) as f32)
            .round()
            .clamp(0.0, (count - 1) as f32) as usize
    };
    Some((ctx.vis_start + rel, pos))
}

fn draw_cartesian_hover(
    ctx: &CartesianContext<'_>,
    hi: usize,
    cursor_pos: Point,
    y_fmt: &ValueFormat,
    scene: &mut ChartScene,
) {
    let any_finite_at_hi = ctx
        .visible_indices
        .iter()
        .any(|&si| ctx.values[si].get(hi).is_some_and(|v| v.is_finite()));
    if !any_finite_at_hi {
        return;
    }

    let hx = ctx.x_for(hi);
    if ctx.spec.show_tooltip {
        scene.push(DrawCommand::Line {
            from: Point::new(hx, ctx.plot.y),
            to: Point::new(hx, ctx.plot.bottom()),
            stroke: StrokeStyle::dashed(ctx.palette.crosshair, 1.0, 3.0, 3.0),
        });
    }

    let title = ctx
        .spec
        .labels
        .get(hi)
        .cloned()
        .unwrap_or_else(|| format!("#{}", hi + 1));

    let mut rows = Vec::with_capacity(ctx.visible_indices.len());
    let mut best_click: Option<(f32, ChartClickEvent)> = None;
    let stacked = ctx.spec.stacking != StackingMode::None;
    let stacked_area = stacked && ctx.spec.kind == ChartKind::Area;
    let mut area_stack_acc = 0.0_f32;
    let mut bar_pos_acc = 0.0_f32;
    let mut bar_neg_acc = 0.0_f32;
    let right_axis = ctx.spec.effective_right_axis_ref();
    let right_fmt = &right_axis.format;

    // Precompute grouped/stacked bar geometry parameters at `hi` with zero heap allocations.
    let bar_count = ctx
        .visible_indices
        .iter()
        .filter(|&&i| ctx.spec.series[i].resolved_kind(ctx.spec.kind) == SeriesKind::Bar)
        .count();
    let slot_w = ctx.plot.width / ctx.visible_count().max(1) as f32;
    let group_w = (slot_w * 0.72).max(4.0);
    let stacked_bar_w = group_w.clamp(4.0, 48.0);
    let bar_s_count = bar_count.max(1) as f32;
    let bar_gap = if bar_count > 1 { 3.0 } else { 0.0 };
    let grouped_bar_w = ((group_w - bar_gap * (bar_s_count - 1.0)) / bar_s_count).max(3.0);
    let grouped_total_w = grouped_bar_w * bar_s_count + bar_gap * (bar_s_count - 1.0);
    let mut bar_order_idx = 0usize;

    let pct_total: f32 = if ctx.percent_mode {
        ctx.visible_indices
            .iter()
            .filter(|&&si| {
                if ctx.spec.kind == ChartKind::Bar {
                    ctx.spec.series[si].resolved_kind(ctx.spec.kind) == SeriesKind::Bar
                } else {
                    true
                }
            })
            .filter_map(|&si| ctx.values[si].get(hi).copied())
            .filter(|v| v.is_finite())
            .map(f32::abs)
            .sum::<f32>()
            .max(1e-6)
    } else {
        1.0
    };

    for &si in &ctx.visible_indices {
        let s = &ctx.spec.series[si];
        let resolved_kind = s.resolved_kind(ctx.spec.kind);
        let cur_bar_bi = if resolved_kind == SeriesKind::Bar {
            let bi = bar_order_idx;
            bar_order_idx += 1;
            bi
        } else {
            0
        };

        let Some(&val) = ctx.values[si].get(hi) else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        let col = s.resolved_color(ctx.is_dark);

        let dist_sq = if resolved_kind == SeriesKind::Bar {
            let rect = if stacked {
                let scaled_val = if ctx.percent_mode {
                    (val / pct_total) * 100.0
                } else {
                    val
                };
                let (v0, v1) = if scaled_val >= 0.0 {
                    let s0 = bar_pos_acc;
                    bar_pos_acc += scaled_val;
                    (s0, bar_pos_acc)
                } else {
                    let s0 = bar_neg_acc;
                    bar_neg_acc += scaled_val;
                    (bar_neg_acc, s0)
                };
                let y_top = ctx.y_for_animated(v1, AxisSide::Left);
                let y_bot = ctx.y_for_animated(v0, AxisSide::Left);
                let h = (y_bot - y_top).abs().max(1.0);
                Rect::new(hx - stacked_bar_w * 0.5, y_top.min(y_bot), stacked_bar_w, h)
            } else {
                let zero_y = ctx.baseline_y(s.y_axis);
                let gx = hx - grouped_total_w * 0.5 + cur_bar_bi as f32 * (grouped_bar_w + bar_gap);
                let val_y = ctx.y_for_animated(val, s.y_axis);
                let top_y = val_y.min(zero_y);
                let h = (val_y - zero_y).abs().max(1.0);
                Rect::new(gx, top_y, grouped_bar_w, h)
            };
            rect_distance_sq(rect, cursor_pos)
        } else {
            let plot_val = if stacked_area {
                let v = if ctx.percent_mode {
                    (val / pct_total) * 100.0
                } else {
                    val
                };
                area_stack_acc += v;
                area_stack_acc
            } else {
                val
            };
            let py = ctx.y_for_animated(plot_val, s.y_axis);

            if ctx.spec.show_tooltip {
                scene.push(DrawCommand::FillCircle {
                    center: Point::new(hx, py),
                    radius: 5.4,
                    color: ctx.palette.point_ring_bg,
                });
                scene.push(DrawCommand::FillCircle {
                    center: Point::new(hx, py),
                    radius: 3.5,
                    color: col,
                });
            }

            let dy = cursor_pos.y - py;
            let dx = cursor_pos.x - hx;
            dx * dx + dy * dy
        };

        let fmt = if s.y_axis == AxisSide::Right {
            right_fmt
        } else if ctx.percent_mode {
            &ctx.spec.y_axis.format
        } else {
            y_fmt
        };
        let formatted = if ctx.percent_mode {
            format!(
                "{} ({:.1}%)",
                fmt.format(val),
                (val.abs() / pct_total) * 100.0
            )
        } else {
            fmt.format(val)
        };
        rows.push((col, s.label.clone(), formatted));

        if dist_sq.is_finite() && best_click.as_ref().is_none_or(|(d, _)| dist_sq < *d) {
            best_click = Some((
                dist_sq,
                ChartClickEvent {
                    series_index: si,
                    series_label: s.label.clone(),
                    point_index: hi,
                    label: title.clone(),
                    value: val,
                },
            ));
        }
    }

    if let Some((_, ev)) = best_click {
        scene.hovered_click = Some(ev);
    }
    if ctx.spec.show_tooltip && !rows.is_empty() {
        draw_tooltip(scene, cursor_pos, &title, &rows, ctx.palette);
    }
}

fn render_horizontal_bar(
    rctx: &RenderContext<'_>,
    visible_indices: &[usize],
    legend_entries: Vec<LegendEntry<'_>>,
    legend_insets: LegendInsets,
    scene: &mut ChartScene,
) {
    let spec = rctx.spec;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;

    let n_rows = values.iter().map(|v| v.len()).max().unwrap_or(0);
    if n_rows == 0 {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let bar_radius = if spec.bar_radius.is_finite() {
        spec.bar_radius.max(0.0)
    } else {
        0.0
    };
    let percent_mode = spec.stacking == StackingMode::Percent;
    let stacked = spec.stacking != StackingMode::None;
    let (raw_min, raw_max) = compute_axis_bounds(
        spec,
        values,
        visible_indices,
        AxisSide::Left,
        0,
        n_rows - 1,
        percent_mode,
    );
    let x_scale = if percent_mode {
        NumericScale::from_range(
            0.0,
            100.0,
            5,
            true,
            spec.y_axis.scale,
            Some(0.0),
            Some(100.0),
        )
    } else {
        NumericScale::from_range(
            raw_min,
            raw_max,
            spec.y_axis.tick_count,
            true,
            spec.y_axis.scale,
            spec.y_axis.min,
            spec.y_axis.max,
        )
    };
    let val_fmt: Cow<'_, ValueFormat> = if percent_mode {
        Cow::Owned(ValueFormat {
            notation: ValueNotation::Percent,
            decimals: Some(0),
            ..ValueFormat::default()
        })
    } else {
        Cow::Borrowed(&spec.y_axis.format)
    };

    let cat_w = if spec.show_axes {
        (0..n_rows)
            .map(|i| {
                let lbl = spec.labels.get(i).map(String::as_str).unwrap_or("");
                estimate_text_width(lbl, 10.5)
            })
            .fold(44.0_f32, f32::max)
            .clamp(44.0, 124.0)
            + 12.0
    } else {
        14.0
    };

    let pad_l = cat_w + legend_insets.left;
    let pad_r = 18.0 + legend_insets.right;
    let pad_t = 12.0 + legend_insets.top;
    let pad_b = (if spec.show_axes { 24.0 } else { 10.0 }) + legend_insets.bottom;
    let plot = Rect::new(
        pad_l,
        pad_t,
        (scene.size.width - pad_l - pad_r).max(16.0),
        (scene.size.height - pad_t - pad_b).max(16.0),
    );
    scene.plot_rect = Some(plot);

    let x_for = |v: f32| -> f32 {
        let base = x_scale.baseline();
        let anim = base + (v - base) * progress;
        plot.x + x_scale.normalize(anim).clamp(0.0, 1.0) * plot.width
    };
    let x_raw = |v: f32| -> f32 { plot.x + x_scale.normalize(v).clamp(0.0, 1.0) * plot.width };
    let zero_x = x_raw(x_scale.baseline());

    // Vertical gridlines & X-axis value ticks.
    for &tick in &x_scale.ticks {
        let gx = x_raw(tick);
        if spec.show_grid {
            let is_zero = tick.abs() < 1e-4 && x_scale.crosses_zero();
            scene.push(DrawCommand::Line {
                from: Point::new(gx, plot.y),
                to: Point::new(gx, plot.bottom()),
                stroke: StrokeStyle::solid(
                    if is_zero {
                        palette.zero_line
                    } else {
                        palette.grid
                    },
                    if is_zero { 1.2 } else { 1.0 },
                ),
            });
        }
        if spec.show_axes {
            scene.push(DrawCommand::Text(TextCmd {
                content: val_fmt.format(tick),
                position: Point::new(gx, plot.bottom() + 12.0),
                color: palette.muted,
                size: 10.0,
                align_x: TextAlignH::Center,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    if spec.show_legend {
        draw_legend(scene, legend_entries, spec.legend_position, palette, pad_l);
    }

    let row_h = plot.height / n_rows as f32;
    let hover_row = rctx
        .cursor
        .filter(|pos| pos.x.is_finite() && pos.y.is_finite())
        .and_then(|pos| {
            if plot.contains(pos) {
                let r = (((pos.y - plot.y) / plot.height) * n_rows as f32)
                    .floor()
                    .clamp(0.0, (n_rows - 1) as f32) as usize;
                Some((r, pos))
            } else {
                None
            }
        });
    let highlight_row = spec.show_tooltip.then_some(hover_row).flatten();
    let mut best_click: Option<(f32, ChartClickEvent)> = None;

    for row in 0..n_rows {
        let cy = plot.y + (row as f32 + 0.5) * row_h;
        if spec.show_axes
            && let Some(lbl) = spec.labels.get(row)
        {
            scene.push(DrawCommand::Text(TextCmd {
                content: lbl.clone(),
                position: Point::new(plot.x - 8.0, cy),
                color: palette.muted,
                size: 10.5,
                align_x: TextAlignH::Right,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }

        let is_hovered_row = hover_row.is_some_and(|(hr, _)| hr == row);
        let row_label = if is_hovered_row {
            Some(
                spec.labels
                    .get(row)
                    .cloned()
                    .unwrap_or_else(|| format!("#{}", row + 1)),
            )
        } else {
            None
        };

        let group_h = (row_h * 0.72).max(6.0);
        if stacked {
            let bh = group_h.min(34.0);
            let by = cy - bh * 0.5;
            let total_abs: f32 = if percent_mode {
                visible_indices
                    .iter()
                    .filter_map(|&si| values[si].get(row).copied())
                    .filter(|v| v.is_finite())
                    .map(f32::abs)
                    .sum::<f32>()
                    .max(1e-6)
            } else {
                1.0
            };
            let (last_pos_si, last_neg_si) =
                find_outer_stacked_series(values, visible_indices, row);
            let mut pos_acc = 0.0_f32;
            let mut neg_acc = 0.0_f32;
            for &si in visible_indices {
                let raw = values[si].get(row).copied().unwrap_or(f32::NAN);
                if !raw.is_finite() {
                    continue;
                }
                let val = if percent_mode {
                    (raw / total_abs) * 100.0
                } else {
                    raw
                };
                let (v0, v1) = if val >= 0.0 {
                    let s0 = pos_acc;
                    pos_acc += val;
                    (s0, pos_acc)
                } else {
                    let s0 = neg_acc;
                    neg_acc += val;
                    (neg_acc, s0)
                };
                let x0 = x_for(v0);
                let x1 = x_for(v1);
                let rect = Rect::new(x0.min(x1), by, (x1 - x0).abs().max(1.0), bh);
                let base_col = spec.series[si].resolved_color(is_dark);
                let col = if highlight_row.is_some_and(|(hr, _)| hr == row) {
                    base_col
                } else {
                    base_col.scale_alpha(0.88)
                };
                let is_outer = if val >= 0.0 {
                    last_pos_si == Some(si)
                } else {
                    last_neg_si == Some(si)
                };
                let radius = if is_outer { bar_radius } else { 0.0 };
                let cap = if val >= 0.0 {
                    BarCapSide::Right
                } else {
                    BarCapSide::Left
                };
                push_bar_rect(scene, rect, radius, cap, col);

                if let (Some((_, cursor_pos)), Some(lbl)) = (hover_row, row_label.as_ref())
                    && is_hovered_row
                {
                    let d_sq = rect_distance_sq(rect, cursor_pos);
                    if d_sq.is_finite() && best_click.as_ref().is_none_or(|(d, _)| d_sq < *d) {
                        best_click = Some((
                            d_sq,
                            ChartClickEvent {
                                series_index: si,
                                series_label: spec.series[si].label.clone(),
                                point_index: row,
                                label: lbl.clone(),
                                value: raw,
                            },
                        ));
                    }
                }
            }
        } else {
            let s_count = visible_indices.len() as f32;
            let gap = if visible_indices.len() > 1 { 2.5 } else { 0.0 };
            let bh = ((group_h - gap * (s_count - 1.0)) / s_count).max(3.0);
            let total_h = bh * s_count + gap * (s_count - 1.0);

            for (bi, &si) in visible_indices.iter().enumerate() {
                let raw = values[si].get(row).copied().unwrap_or(f32::NAN);
                if !raw.is_finite() {
                    continue;
                }
                let by = cy - total_h * 0.5 + bi as f32 * (bh + gap);
                let vx = x_for(raw);
                let rect = Rect::new(vx.min(zero_x), by, (vx - zero_x).abs().max(1.0), bh);
                let base_col = spec.series[si].resolved_color(is_dark);
                let col = if highlight_row.is_some_and(|(hr, _)| hr == row) {
                    base_col
                } else {
                    base_col.scale_alpha(0.86)
                };
                let cap = if raw >= 0.0 {
                    BarCapSide::Right
                } else {
                    BarCapSide::Left
                };
                push_bar_rect(scene, rect, bar_radius, cap, col);
                if spec.show_values {
                    let tx = if raw >= 0.0 {
                        (rect.right() + 5.0).min(plot.right() - 4.0)
                    } else {
                        (rect.x - 5.0).max(plot.x + 4.0)
                    };
                    scene.push(DrawCommand::Text(TextCmd {
                        content: val_fmt.format(raw),
                        position: Point::new(tx, by + bh * 0.5),
                        color: palette.muted,
                        size: 9.5,
                        align_x: if raw >= 0.0 {
                            TextAlignH::Left
                        } else {
                            TextAlignH::Right
                        },
                        align_y: TextAlignV::Center,
                        bold: false,
                    }));
                }

                if let (Some((_, cursor_pos)), Some(lbl)) = (hover_row, row_label.as_ref())
                    && is_hovered_row
                {
                    let d_sq = rect_distance_sq(rect, cursor_pos);
                    if d_sq.is_finite() && best_click.as_ref().is_none_or(|(d, _)| d_sq < *d) {
                        best_click = Some((
                            d_sq,
                            ChartClickEvent {
                                series_index: si,
                                series_label: spec.series[si].label.clone(),
                                point_index: row,
                                label: lbl.clone(),
                                value: raw,
                            },
                        ));
                    }
                }
            }
        }
    }

    if let Some((_, ev)) = best_click {
        scene.hovered_click = Some(ev);
    }

    if let Some((hr, cursor_pos)) = hover_row {
        let title = spec
            .labels
            .get(hr)
            .cloned()
            .unwrap_or_else(|| format!("#{}", hr + 1));
        let pct_total: f32 = if percent_mode {
            visible_indices
                .iter()
                .filter_map(|&si| values[si].get(hr).copied())
                .filter(|v| v.is_finite())
                .map(f32::abs)
                .sum::<f32>()
                .max(1e-6)
        } else {
            1.0
        };
        let mut rows = Vec::with_capacity(visible_indices.len());
        for &si in visible_indices {
            if let Some(&val) = values[si].get(hr)
                && val.is_finite()
            {
                let col = spec.series[si].resolved_color(is_dark);
                let formatted = if percent_mode {
                    format!(
                        "{} ({:.1}%)",
                        spec.y_axis.format.format(val),
                        (val.abs() / pct_total) * 100.0
                    )
                } else {
                    spec.y_axis.format.format(val)
                };
                rows.push((col, spec.series[si].label.clone(), formatted));
            }
        }
        if spec.show_tooltip && !rows.is_empty() {
            draw_tooltip(scene, cursor_pos, &title, &rows, palette);
        }
    }
}
