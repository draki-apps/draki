//! Scatter & Bubble chart renderer with numeric X/Y axes, negative ranges, variable bubble radii,
//! reference lines/bands, interactive legend toggling, and nearest-point hover/click hit-testing.

use std::borrow::Cow;

use crate::render::{
    LegendEntry, RenderContext, draw_empty_state, draw_legend, draw_tooltip, measure_legend,
};
use crate::scale::{NumericScale, safe_clamp_f32};
use crate::scene::{
    ChartScene, DrawCommand, Point, Rect, StrokeStyle, TextAlignH, TextAlignV, TextCmd,
    estimate_text_width,
};
use crate::spec::{AxisScale, ChartClickEvent, RefAxis};

pub(crate) fn render_scatter(rctx: &RenderContext<'_>, scene: &mut ChartScene) {
    let spec = rctx.spec;
    let state = rctx.state;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;
    let legend_entries: Vec<LegendEntry<'_>> = if spec.show_legend {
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

    let legend_insets = if spec.show_legend {
        measure_legend(&legend_entries, spec.legend_position, scene.size)
    } else {
        Default::default()
    };

    let mut x_min = f32::INFINITY;
    let mut x_max = f32::NEG_INFINITY;
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    let mut s_min = f32::INFINITY;
    let mut s_max = f32::NEG_INFINITY;

    for &si in &visible_indices {
        let ser = &spec.series[si];
        for (pi, &yv) in values[si].iter().enumerate() {
            if !yv.is_finite() {
                continue;
            }
            let xv = ser.x_values.get(pi).copied().unwrap_or(pi as f32);
            if !xv.is_finite() {
                continue;
            }
            x_min = x_min.min(xv);
            x_max = x_max.max(xv);
            y_min = y_min.min(yv);
            y_max = y_max.max(yv);
            if let Some(&sv) = ser.size_values.get(pi)
                && sv.is_finite()
                && sv >= 0.0
            {
                s_min = s_min.min(sv);
                s_max = s_max.max(sv);
            }
        }
    }

    if !x_min.is_finite() || !y_min.is_finite() {
        if spec.show_legend {
            draw_legend(scene, legend_entries, spec.legend_position, palette, 16.0);
        }
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    // Include finite reference annotations in scatter domain so thresholds remain visible.
    for rl in &spec.reference_lines {
        if !rl.value.is_finite() {
            continue;
        }
        match rl.axis {
            RefAxis::X => {
                x_min = x_min.min(rl.value);
                x_max = x_max.max(rl.value);
            }
            RefAxis::Y | RefAxis::YRight => {
                y_min = y_min.min(rl.value);
                y_max = y_max.max(rl.value);
            }
        }
    }
    for rb in &spec.reference_bands {
        if !rb.from.is_finite() || !rb.to.is_finite() {
            continue;
        }
        match rb.axis {
            RefAxis::X => {
                x_min = x_min.min(rb.from).min(rb.to);
                x_max = x_max.max(rb.from).max(rb.to);
            }
            RefAxis::Y | RefAxis::YRight => {
                y_min = y_min.min(rb.from).min(rb.to);
                y_max = y_max.max(rb.from).max(rb.to);
            }
        }
    }

    let x_scale = NumericScale::from_range(
        x_min,
        x_max,
        spec.x_axis.tick_count,
        false,
        spec.x_axis.scale,
        spec.x_axis.min,
        spec.x_axis.max,
    );
    let y_scale = NumericScale::from_range(
        y_min,
        y_max,
        spec.y_axis.tick_count,
        false,
        spec.y_axis.scale,
        spec.y_axis.min,
        spec.y_axis.max,
    );

    let show_y = spec.show_axes && spec.y_axis.show;
    let show_x = spec.show_axes && spec.x_axis.show;

    let y_tick_labels: Vec<String> = if show_y {
        y_scale
            .ticks
            .iter()
            .map(|&t| spec.y_axis.format.format(t))
            .collect()
    } else {
        Vec::new()
    };

    let left_w = if show_y {
        y_tick_labels
            .iter()
            .map(|lbl| estimate_text_width(lbl, 10.0))
            .fold(28.0_f32, f32::max)
            .clamp(30.0, 72.0)
            + 12.0
    } else {
        14.0
    };

    let pad_l = left_w + legend_insets.left;
    let pad_r = 16.0 + legend_insets.right;
    let pad_t = 14.0
        + legend_insets.top
        + if spec.y_axis.title.is_some() {
            12.0
        } else {
            0.0
        };
    let pad_b = (if show_x { 24.0 } else { 12.0 })
        + if spec.x_axis.title.is_some() {
            16.0
        } else {
            0.0
        }
        + legend_insets.bottom;

    let plot = Rect::new(
        pad_l,
        pad_t,
        (scene.size.width - pad_l - pad_r).max(16.0),
        (scene.size.height - pad_t - pad_b).max(16.0),
    );
    scene.plot_rect = Some(plot);

    let total_points: usize = visible_indices.iter().map(|&si| values[si].len()).sum();
    scene
        .commands
        .reserve(total_points * 2 + y_scale.ticks.len() * 2 + x_scale.ticks.len() * 2 + 32);

    let (zoom_lo, zoom_hi) = if spec.zoomable {
        state.sanitized_zoom_range()
    } else {
        (0.0, 1.0)
    };
    let inv_zoom_span = 1.0 / (zoom_hi - zoom_lo).max(0.05);

    let x_inv_span = linear_inv_span(&x_scale);
    let y_inv_span = linear_inv_span(&y_scale);

    let x_for = |xv: f32| -> f32 {
        let raw_norm = if let Some(inv) = x_inv_span
            && xv.is_finite()
        {
            let n = (f64::from(xv) - f64::from(x_scale.min)) * inv;
            if n.is_finite() { n as f32 } else { 0.0 }
        } else {
            x_scale.normalize(xv)
        };
        let z_norm = (raw_norm - zoom_lo) * inv_zoom_span;
        let px = plot.x + z_norm * plot.width;
        if px.is_finite() { px } else { plot.x }
    };
    let y_for = |yv: f32| -> f32 {
        let norm = if let Some(inv) = y_inv_span
            && yv.is_finite()
        {
            let n = (f64::from(yv) - f64::from(y_scale.min)) * inv;
            if n.is_finite() { n as f32 } else { 0.0 }
        } else {
            y_scale.normalize(yv)
        };
        let py = plot.y + plot.height * (1.0 - norm);
        if py.is_finite() { py } else { plot.bottom() }
    };

    // Gridlines and ticks.
    let mut y_labels_iter = y_tick_labels.into_iter();
    for &ty in &y_scale.ticks {
        let gy = y_for(ty);
        if spec.show_grid {
            let is_zero = ty.abs() < 1e-4 && y_scale.crosses_zero();
            scene.push(DrawCommand::Line {
                from: Point::new(plot.x, gy),
                to: Point::new(plot.right(), gy),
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
        if show_y && let Some(content) = y_labels_iter.next() {
            scene.push(DrawCommand::Text(TextCmd {
                content,
                position: Point::new(plot.x - 7.0, gy),
                color: palette.muted,
                size: 10.0,
                align_x: TextAlignH::Right,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    for &tx in &x_scale.ticks {
        let gx = x_for(tx);
        if gx < plot.x - 2.0 || gx > plot.right() + 2.0 {
            continue;
        }
        if spec.show_grid {
            let is_zero = tx.abs() < 1e-4 && x_scale.crosses_zero();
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
        if show_x {
            scene.push(DrawCommand::Text(TextCmd {
                content: spec.x_axis.format.format(tx),
                position: Point::new(gx, plot.bottom() + 12.0),
                color: palette.muted,
                size: 10.0,
                align_x: TextAlignH::Center,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    if let Some(ref title) = spec.y_axis.title
        && show_y
    {
        scene.push(DrawCommand::Text(TextCmd {
            content: title.clone(),
            position: Point::new(plot.x, (plot.y - 11.0).max(6.0)),
            color: palette.muted,
            size: 10.0,
            align_x: TextAlignH::Left,
            align_y: TextAlignV::Center,
            bold: true,
        }));
    }
    if let Some(ref title) = spec.x_axis.title
        && show_x
    {
        scene.push(DrawCommand::Text(TextCmd {
            content: title.clone(),
            position: Point::new(plot.x + plot.width * 0.5, plot.bottom() + 26.0),
            color: palette.muted,
            size: 10.5,
            align_x: TextAlignH::Center,
            align_y: TextAlignV::Center,
            bold: true,
        }));
    }

    // Reference bands (behind points).
    for band in &spec.reference_bands {
        if !band.from.is_finite() || !band.to.is_finite() {
            continue;
        }
        let col = if is_dark { band.dark_color } else { band.color };
        let rect = match band.axis {
            RefAxis::X => {
                let x1 = safe_clamp_f32(x_for(band.from), plot.x, plot.right());
                let x2 = safe_clamp_f32(x_for(band.to), plot.x, plot.right());
                Rect::new(x1.min(x2), plot.y, (x2 - x1).abs(), plot.height)
            }
            RefAxis::Y | RefAxis::YRight => {
                let y1 = safe_clamp_f32(y_for(band.from), plot.y, plot.bottom());
                let y2 = safe_clamp_f32(y_for(band.to), plot.y, plot.bottom());
                Rect::new(plot.x, y1.min(y2), plot.width, (y2 - y1).abs())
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

    if spec.show_legend {
        draw_legend(scene, legend_entries, spec.legend_position, palette, pad_l);
    }

    // Reference lines.
    for rl in &spec.reference_lines {
        if !rl.value.is_finite() {
            continue;
        }
        let col = if is_dark { rl.dark_color } else { rl.color };
        let stroke = if rl.dashed {
            StrokeStyle::dashed(col, 1.2, 5.0, 4.0)
        } else {
            StrokeStyle::solid(col, 1.2)
        };
        match rl.axis {
            RefAxis::X => {
                let x = x_for(rl.value);
                if x >= plot.x && x <= plot.right() {
                    scene.push(DrawCommand::Line {
                        from: Point::new(x, plot.y),
                        to: Point::new(x, plot.bottom()),
                        stroke,
                    });
                    if let Some(ref lbl) = rl.label {
                        scene.push(DrawCommand::Text(TextCmd {
                            content: lbl.clone(),
                            position: Point::new(x + 4.0, plot.y + 9.0),
                            color: col,
                            size: 9.5,
                            align_x: TextAlignH::Left,
                            align_y: TextAlignV::Center,
                            bold: true,
                        }));
                    }
                }
            }
            RefAxis::Y | RefAxis::YRight => {
                let y = y_for(rl.value);
                if y >= plot.y && y <= plot.bottom() {
                    scene.push(DrawCommand::Line {
                        from: Point::new(plot.x, y),
                        to: Point::new(plot.right(), y),
                        stroke,
                    });
                    if let Some(ref lbl) = rl.label {
                        scene.push(DrawCommand::Text(TextCmd {
                            content: lbl.clone(),
                            position: Point::new(plot.right() - 4.0, (y - 7.0).max(plot.y + 6.0)),
                            color: col,
                            size: 9.5,
                            align_x: TextAlignH::Right,
                            align_y: TextAlignV::Center,
                            bold: true,
                        }));
                    }
                }
            }
        }
    }

    // Hit-test nearest bubble/point to cursor using squared distance (zero `sqrt()` in loop).
    struct HitCandidate {
        dist_sq: f32,
        si: usize,
        pi: usize,
        pt: Point,
        radius: f32,
        xv: f32,
        yv: f32,
        sv: Option<f32>,
    }
    let mut best: Option<HitCandidate> = None;
    let finite_cursor = rctx.cursor.filter(|c| c.x.is_finite() && c.y.is_finite());
    let cull_min_x = plot.x - 16.0;
    let cull_max_x = plot.right() + 16.0;
    let cull_min_y = plot.y - 16.0;
    let cull_max_y = plot.bottom() + 16.0;

    scene.push(DrawCommand::PushClip(Rect::new(
        plot.x - 12.0,
        plot.y - 12.0,
        plot.width + 24.0,
        plot.height + 24.0,
    )));

    let s_span = if s_min.is_finite() && s_max.is_finite() {
        f64::from(s_max) - f64::from(s_min)
    } else {
        0.0
    };
    let has_s_span = s_span.is_finite() && s_span.abs() >= 1e-6;

    for &si in &visible_indices {
        let ser = &spec.series[si];
        let col = ser.resolved_color(is_dark);
        let fill_col = col.scale_alpha(0.72);
        let stroke = StrokeStyle::solid(col, 1.3);
        let fallback_r = if ser.point_radius.is_finite() {
            ser.point_radius.max(4.5)
        } else {
            4.5
        };
        for (pi, &yv) in values[si].iter().enumerate() {
            if !yv.is_finite() {
                continue;
            }
            let xv = ser.x_values.get(pi).copied().unwrap_or(pi as f32);
            if !xv.is_finite() {
                continue;
            }
            let pt = Point::new(x_for(xv), y_for(yv));
            if !pt.x.is_finite()
                || !pt.y.is_finite()
                || pt.x < cull_min_x
                || pt.x > cull_max_x
                || pt.y < cull_min_y
                || pt.y > cull_max_y
            {
                continue;
            }
            let sv = ser
                .size_values
                .get(pi)
                .copied()
                .filter(|v| v.is_finite() && *v >= 0.0);
            let base_r = if let Some(size_val) = sv {
                let norm = if has_s_span {
                    (((f64::from(size_val) - f64::from(s_min)) / s_span) as f32).clamp(0.0, 1.0)
                } else {
                    0.5
                };
                5.0 + norm * 13.0
            } else {
                fallback_r
            };
            let r = (base_r * progress).max(1.5);

            scene.push(DrawCommand::FillCircle {
                center: pt,
                radius: r,
                color: fill_col,
            });
            scene.push(DrawCommand::StrokeCircle {
                center: pt,
                radius: r,
                stroke,
            });

            if let Some(cursor) = finite_cursor {
                let dx = cursor.x - pt.x;
                let dy = cursor.y - pt.y;
                let d_sq = dx * dx + dy * dy;
                let max_r = r + 14.0;
                if d_sq.is_finite()
                    && d_sq <= max_r * max_r
                    && best.as_ref().is_none_or(|b| d_sq < b.dist_sq)
                {
                    best = Some(HitCandidate {
                        dist_sq: d_sq,
                        si,
                        pi,
                        pt,
                        radius: r,
                        xv,
                        yv,
                        sv,
                    });
                }
            }
        }
    }
    scene.push(DrawCommand::PopClip);

    if let Some(hit) = best {
        let ser = &spec.series[hit.si];
        let col = ser.resolved_color(is_dark);
        let title = spec
            .labels
            .get(hit.pi)
            .cloned()
            .unwrap_or_else(|| ser.label.clone());
        scene.hovered_click = Some(ChartClickEvent {
            series_index: hit.si,
            series_label: ser.label.clone(),
            point_index: hit.pi,
            label: title.clone(),
            value: hit.yv,
        });
        if spec.show_tooltip {
            scene.push(DrawCommand::StrokeCircle {
                center: hit.pt,
                radius: hit.radius + 3.0,
                stroke: StrokeStyle::solid(col, 2.0),
            });
            let mut rows = Vec::with_capacity(3);
            rows.push((col, "X".to_string(), spec.x_axis.format.format(hit.xv)));
            rows.push((col, "Y".to_string(), spec.y_axis.format.format(hit.yv)));
            if let Some(sv) = hit.sv {
                rows.push((col, "Size".to_string(), spec.y_axis.format.format(sv)));
            }
            draw_tooltip(
                scene,
                finite_cursor.unwrap_or(hit.pt),
                &title,
                &rows,
                palette,
            );
        }
    }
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
