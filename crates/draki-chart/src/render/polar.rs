//! Polar & radial chart renderers: Donut/Pie, Radar (Spider), and Radial Gauge / Progress Rings.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::render::{
    LegendEntry, RenderContext, draw_empty_state, draw_legend, draw_tooltip, measure_legend,
};
use crate::scale::nice_max;
use crate::scene::{
    ChartScene, DrawCommand, PathCmd, Point, StrokeStyle, TextAlignH, TextAlignV, TextCmd,
};
use crate::spec::{
    ChartClickEvent, ChartColor, LegendPosition, default_dark_palette, default_light_palette,
};

pub(crate) fn render_donut(rctx: &RenderContext<'_>, scene: &mut ChartScene) {
    let spec = rctx.spec;
    let state = rctx.state;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;
    let default_pal = if is_dark {
        default_dark_palette()
    } else {
        default_light_palette()
    };

    // Single-series donut splits points into slices; multi-series sums each series into a slice.
    let single_series = spec.series.len() == 1;
    let raw_slices: Vec<(usize, usize, String, f32, ChartColor)> = if single_series {
        values[0]
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let lbl = spec
                    .labels
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("#{}", i + 1));
                let val = if v.is_finite() { v.max(0.0) } else { 0.0 };
                (0, i, lbl, val, default_pal[i % default_pal.len()])
            })
            .collect()
    } else {
        spec.series
            .iter()
            .enumerate()
            .map(|(si, s)| {
                let sum: f32 = values[si]
                    .iter()
                    .copied()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .sum();
                (si, si, s.label.clone(), sum, s.resolved_color(is_dark))
            })
            .collect()
    };

    let legend_pos = if spec.legend_position == LegendPosition::Top && scene.size.width > 240.0 {
        LegendPosition::Right
    } else {
        spec.legend_position
    };

    let legend_entries: Vec<LegendEntry> = raw_slices
        .iter()
        .enumerate()
        .map(|(idx, (_, _, lbl, val, col))| {
            let hidden = state.is_series_hidden(idx);
            LegendEntry {
                series_index: idx,
                label: format!("{lbl} ({})", spec.y_axis.format.format(*val)),
                color: *col,
                hidden,
            }
        })
        .collect();

    let legend_insets = if spec.show_legend {
        measure_legend(&legend_entries, legend_pos, scene.size)
    } else {
        Default::default()
    };

    let active_slices: Vec<(usize, usize, String, f32, ChartColor)> = raw_slices
        .into_iter()
        .enumerate()
        .filter(|(idx, _)| !state.is_series_hidden(*idx))
        .map(|(_, item)| item)
        .collect();

    let total: f32 = active_slices.iter().map(|(_, _, _, v, _)| *v).sum();
    if total <= 0.0 {
        if spec.show_legend {
            draw_legend(scene, &legend_entries, legend_pos, palette, 12.0);
        }
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let avail_w = (scene.size.width - legend_insets.left - legend_insets.right).max(32.0);
    let avail_h = (scene.size.height - legend_insets.top - legend_insets.bottom).max(32.0);
    let cx = legend_insets.left + avail_w * 0.5;
    let cy = legend_insets.top + avail_h * 0.5;
    let outer_r = (avail_w.min(avail_h) * (if spec.show_values { 0.37 } else { 0.44 })).max(16.0);
    let inner_r = outer_r * spec.donut_ratio.clamp(0.0, 0.9);

    let full_start = normalize_start_rad(spec.start_angle_deg);
    let full_sweep = finite_sweep(spec.start_angle_deg, spec.end_angle_deg);

    let mut cur_angle = full_start;
    let mut hovered: Option<(usize, usize, String, f32, f32, ChartColor, Point)> = None;

    for (si, pi, lbl, val, col) in &active_slices {
        let frac = val / total;
        let sweep = frac * full_sweep * progress;
        if sweep <= 0.001 {
            continue;
        }
        let end_angle = cur_angle + sweep;
        let mut is_hover = false;

        if let Some(pos) = finite_cursor(state.cursor) {
            let dx = pos.x - cx;
            let dy = pos.y - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist.is_finite()
                && dist >= inner_r
                && dist <= outer_r + 8.0
                && let Some(ang) = wrap_angle_from(dy.atan2(dx), full_start)
                && ang >= cur_angle
                && ang <= end_angle
            {
                is_hover = true;
                hovered = Some((*si, *pi, lbl.clone(), *val, frac * 100.0, *col, pos));
            }
        }

        let mid = cur_angle + sweep * 0.5;
        let pop = if is_hover { 4.5 } else { 0.0 };
        let sx = cx + mid.cos() * pop;
        let sy = cy + mid.sin() * pop;
        let r_out = if is_hover { outer_r + 2.5 } else { outer_r };

        let path = annular_sector_path(sx, sy, inner_r, r_out, cur_angle, sweep);
        scene.push(DrawCommand::FillPath {
            commands: path,
            color: *col,
        });

        if spec.show_values && frac >= 0.05 && progress > 0.85 {
            let lr = outer_r + 14.0;
            let lx = cx + mid.cos() * lr;
            let ly = cy + mid.sin() * lr;
            scene.push(DrawCommand::Text(TextCmd {
                content: format!("{:.0}%", frac * 100.0),
                position: Point::new(lx, ly),
                color: palette.muted,
                size: 10.0,
                align_x: if mid.cos() >= 0.0 {
                    TextAlignH::Left
                } else {
                    TextAlignH::Right
                },
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }

        cur_angle = end_angle;
    }

    // Center KPI readout for donuts.
    if inner_r > 22.0 {
        let (big_text, sub_text) = if let Some((_, _, ref lbl, val, pct, _, _)) = hovered {
            (spec.y_axis.format.format(val), format!("{lbl} · {pct:.0}%"))
        } else {
            (spec.y_axis.format.format(total), "Total".to_string())
        };
        scene.push(DrawCommand::Text(TextCmd {
            content: big_text,
            position: Point::new(cx, cy - 5.0),
            color: palette.text,
            size: 15.5,
            align_x: TextAlignH::Center,
            align_y: TextAlignV::Center,
            bold: true,
        }));
        scene.push(DrawCommand::Text(TextCmd {
            content: sub_text,
            position: Point::new(cx, cy + 11.0),
            color: palette.muted,
            size: 9.5,
            align_x: TextAlignH::Center,
            align_y: TextAlignV::Center,
            bold: false,
        }));
    }

    if spec.show_legend {
        draw_legend(scene, &legend_entries, legend_pos, palette, 12.0);
    }

    if let Some((si, pi, lbl, val, pct, col, pos)) = hovered {
        scene.hovered_click = Some(ChartClickEvent {
            series_index: si,
            series_label: spec
                .series
                .get(si)
                .map(|s| s.label.clone())
                .unwrap_or_else(|| lbl.clone()),
            point_index: pi,
            label: lbl.clone(),
            value: val,
        });
        if spec.show_tooltip {
            draw_tooltip(
                scene,
                pos,
                &lbl,
                &[(
                    col,
                    "Value".to_string(),
                    format!("{} ({pct:.1}%)", spec.y_axis.format.format(val)),
                )],
                palette,
            );
        }
    }
}

pub(crate) fn render_radar(rctx: &RenderContext<'_>, scene: &mut ChartScene) {
    let spec = rctx.spec;
    let state = rctx.state;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;
    let n_axes = spec
        .labels
        .len()
        .max(values.iter().map(Vec::len).max().unwrap_or(0));
    if n_axes < 3 {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let legend_entries: Vec<LegendEntry> = spec
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| LegendEntry {
            series_index: i,
            label: s.label.clone(),
            color: s.resolved_color(is_dark),
            hidden: state.is_series_hidden(i),
        })
        .collect();
    let visible_indices: Vec<usize> = (0..spec.series.len())
        .filter(|&i| !state.is_series_hidden(i))
        .collect();
    let legend_insets = if spec.show_legend {
        measure_legend(&legend_entries, spec.legend_position, scene.size)
    } else {
        Default::default()
    };

    if visible_indices.is_empty() {
        if spec.show_legend {
            draw_legend(scene, &legend_entries, spec.legend_position, palette, 12.0);
        }
        draw_empty_state(scene, palette, Some("All series hidden"));
        return;
    }

    let raw_max = visible_indices
        .iter()
        .flat_map(|&si| values[si].iter().copied())
        .filter(|v| v.is_finite())
        .fold(0.0_f32, f32::max);
    let max_val = spec.y_axis.max.unwrap_or_else(|| nice_max(raw_max)).max(1e-4);

    let avail_w = (scene.size.width - legend_insets.left - legend_insets.right).max(40.0);
    let avail_h = (scene.size.height - legend_insets.top - legend_insets.bottom).max(40.0);
    let cx = legend_insets.left + avail_w * 0.5;
    let cy = legend_insets.top + avail_h * 0.5;
    let radius = (avail_w.min(avail_h) * 0.37).max(20.0);

    let angle_for = |i: usize| -> f32 { -FRAC_PI_2 + (i as f32 / n_axes as f32) * TAU };

    // Concentric polygon web rings & spokes.
    let rings = 4usize;
    if spec.show_grid {
        for r_idx in 1..=rings {
            let rr = radius * (r_idx as f32 / rings as f32);
            let mut cmds = Vec::with_capacity(n_axes + 2);
            for i in 0..n_axes {
                let a = angle_for(i);
                let pt = Point::new(cx + a.cos() * rr, cy + a.sin() * rr);
                if i == 0 {
                    cmds.push(PathCmd::MoveTo(pt));
                } else {
                    cmds.push(PathCmd::LineTo(pt));
                }
            }
            cmds.push(PathCmd::Close);
            scene.push(DrawCommand::StrokePath {
                commands: cmds,
                stroke: StrokeStyle::solid(palette.grid, 1.0),
            });
        }
        for i in 0..n_axes {
            let a = angle_for(i);
            scene.push(DrawCommand::Line {
                from: Point::new(cx, cy),
                to: Point::new(cx + a.cos() * radius, cy + a.sin() * radius),
                stroke: StrokeStyle::solid(palette.grid, 1.0),
            });
        }
    }

    // Spoke labels.
    if spec.show_axes {
        for i in 0..n_axes {
            let a = angle_for(i);
            let lbl = spec
                .labels
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("Axis {}", i + 1));
            let lx = cx + a.cos() * (radius + 15.0);
            let ly = cy + a.sin() * (radius + 14.0);
            let align_x = if a.cos().abs() < 0.25 {
                TextAlignH::Center
            } else if a.cos() > 0.0 {
                TextAlignH::Left
            } else {
                TextAlignH::Right
            };
            scene.push(DrawCommand::Text(TextCmd {
                content: lbl,
                position: Point::new(lx, ly),
                color: palette.muted,
                size: 10.5,
                align_x,
                align_y: TextAlignV::Center,
                bold: false,
            }));
        }
    }

    // Hover spoke detection by polar angle.
    let hovered_axis = finite_cursor(state.cursor).and_then(|pos| {
        let dx = pos.x - cx;
        let dy = pos.y - cy;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist.is_finite() && dist <= radius + 24.0 {
            let ang = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU);
            if !ang.is_finite() || n_axes == 0 {
                return None;
            }
            let idx = ((ang / TAU) * n_axes as f32).round() as usize % n_axes;
            Some((idx, pos))
        } else {
            None
        }
    });

    // Draw series polygons.
    for &si in &visible_indices {
        let ser = &spec.series[si];
        let col = ser.resolved_color(is_dark);
        let mut pts = Vec::with_capacity(n_axes);
        let mut cmds = Vec::with_capacity(n_axes + 2);
        for i in 0..n_axes {
            let v = values[si]
                .get(i)
                .copied()
                .filter(|x| x.is_finite())
                .unwrap_or(0.0);
            let frac = (v.max(0.0) / max_val).clamp(0.0, 1.0) * progress;
            let a = angle_for(i);
            let pt = Point::new(cx + a.cos() * radius * frac, cy + a.sin() * radius * frac);
            pts.push(pt);
            if i == 0 {
                cmds.push(PathCmd::MoveTo(pt));
            } else {
                cmds.push(PathCmd::LineTo(pt));
            }
        }
        cmds.push(PathCmd::Close);

        scene.push(DrawCommand::FillPath {
            commands: cmds.clone(),
            color: col.scale_alpha(0.22),
        });
        scene.push(DrawCommand::StrokePath {
            commands: cmds,
            stroke: StrokeStyle::solid(col, ser.stroke_width),
        });
        for (i, &pt) in pts.iter().enumerate() {
            let active = spec.show_tooltip && hovered_axis.is_some_and(|(hi, _)| hi == i);
            if ser.show_points || active {
                scene.push(DrawCommand::FillCircle {
                    center: pt,
                    radius: if active { 4.8 } else { 3.0 },
                    color: palette.point_ring_bg,
                });
                scene.push(DrawCommand::FillCircle {
                    center: pt,
                    radius: if active { 3.2 } else { 2.0 },
                    color: col,
                });
            }
        }
    }

    if spec.show_legend {
        draw_legend(scene, &legend_entries, spec.legend_position, palette, 12.0);
    }

    if let Some((hi, pos)) = hovered_axis {
        let title = spec
            .labels
            .get(hi)
            .cloned()
            .unwrap_or_else(|| format!("Axis {}", hi + 1));
        let mut rows = Vec::new();
        for &si in &visible_indices {
            let ser = &spec.series[si];
            let v = values[si].get(hi).copied().unwrap_or(0.0);
            let col = ser.resolved_color(is_dark);
            rows.push((col, ser.label.clone(), spec.y_axis.format.format(v)));
            if scene.hovered_click.is_none() {
                scene.hovered_click = Some(ChartClickEvent {
                    series_index: si,
                    series_label: ser.label.clone(),
                    point_index: hi,
                    label: title.clone(),
                    value: v,
                });
            }
        }
        if spec.show_tooltip {
            draw_tooltip(scene, pos, &title, &rows, palette);
        }
    }
}

pub(crate) fn render_radial(rctx: &RenderContext<'_>, scene: &mut ChartScene) {
    let spec = rctx.spec;
    let state = rctx.state;
    let values = rctx.values;
    let palette = rctx.palette;
    let is_dark = rctx.is_dark;
    let progress = rctx.progress;
    let default_pal = if is_dark {
        default_dark_palette()
    } else {
        default_light_palette()
    };

    // Each series (or each point of a single series) becomes a concentric progress ring.
    let single = spec.series.len() == 1;
    let items: Vec<(usize, usize, String, f32, ChartColor)> = if single {
        values
            .first()
            .map(|series| {
                series
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let lbl = spec
                            .labels
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| spec.series[0].label.clone());
                        let col = if series.len() == 1 {
                            spec.series[0].resolved_color(is_dark)
                        } else {
                            default_pal[i % default_pal.len()]
                        };
                        let val = if v.is_finite() { v.max(0.0) } else { 0.0 };
                        (0, i, lbl, val, col)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        spec.series
            .iter()
            .enumerate()
            .map(|(si, s)| {
                let raw = values.get(si).and_then(|v| v.first()).copied().unwrap_or(0.0);
                let val = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
                (si, 0, s.label.clone(), val, s.resolved_color(is_dark))
            })
            .collect()
    };

    if items.is_empty() {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let legend_entries: Vec<LegendEntry> = if single {
        items
            .iter()
            .enumerate()
            .map(|(idx, (_, _, lbl, val, col))| LegendEntry {
                series_index: idx,
                label: format!("{lbl} ({})", spec.y_axis.format.format(*val)),
                color: *col,
                hidden: state.is_series_hidden(idx),
            })
            .collect()
    } else {
        items
            .iter()
            .map(|(si, _, lbl, val, col)| LegendEntry {
                series_index: *si,
                label: format!("{lbl} ({})", spec.y_axis.format.format(*val)),
                color: *col,
                hidden: state.is_series_hidden(*si),
            })
            .collect()
    };
    let visible: Vec<(usize, usize, String, f32, ChartColor)> = items
        .iter()
        .enumerate()
        .filter(|(idx, (si, _, _, _, _))| {
            if single {
                !state.is_series_hidden(*idx)
            } else {
                !state.is_series_hidden(*si)
            }
        })
        .map(|(_, item)| item.clone())
        .collect();
    let legend_pos = if spec.legend_position == LegendPosition::Top && scene.size.width > 240.0 {
        LegendPosition::Right
    } else {
        spec.legend_position
    };
    let legend_insets = if spec.show_legend && items.len() > 1 {
        measure_legend(&legend_entries, legend_pos, scene.size)
    } else {
        Default::default()
    };

    if visible.is_empty() {
        if spec.show_legend && items.len() > 1 {
            draw_legend(scene, &legend_entries, legend_pos, palette, 12.0);
        }
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let max_val = if spec.y_axis.max.is_some_and(|v| v.is_finite() && v > 0.0) {
        spec.y_axis.max.unwrap()
    } else {
        100.0
    };
    let max_val = max_val.max(1e-4);
    let avail_w = (scene.size.width - legend_insets.left - legend_insets.right).max(36.0);
    let avail_h = (scene.size.height - legend_insets.top - legend_insets.bottom).max(36.0);
    let cx = legend_insets.left + avail_w * 0.5;
    let sweep_deg = spec.end_angle_deg - spec.start_angle_deg;
    let is_semi = sweep_deg.is_finite() && sweep_deg.abs() <= 210.0;
    let cy = if is_semi {
        legend_insets.top + avail_h * 0.72
    } else {
        legend_insets.top + avail_h * 0.5
    };
    let max_r = (avail_w.min(avail_h) * (if is_semi { 0.54 } else { 0.44 })).max(20.0);
    let min_r = max_r * spec.donut_ratio.clamp(0.25, 0.82);
    let count = visible.len() as f32;
    let gap = if visible.len() > 1 { 5.0 } else { 0.0 };
    let ring_w = (((max_r - min_r) - gap * (count - 1.0)) / count).clamp(6.0, 18.0);

    let start_rad = normalize_start_rad(spec.start_angle_deg);
    let full_sweep = finite_sweep(spec.start_angle_deg, spec.end_angle_deg);

    let mut hovered: Option<(usize, usize, String, f32, ChartColor, Point)> = None;

    for (idx, (si, pi, lbl, val, col)) in visible.iter().enumerate() {
        let r_outer = max_r - idx as f32 * (ring_w + gap);
        let r_inner = (r_outer - ring_w).max(6.0);

        // Background track ring.
        let track = annular_sector_path(cx, cy, r_inner, r_outer, start_rad, full_sweep);
        scene.push(DrawCommand::FillPath {
            commands: track,
            color: palette.track_bg,
        });

        let frac = if val.is_finite() && max_val.is_finite() {
            (val / max_val).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sweep = frac * full_sweep * progress;
        if sweep.is_finite() && sweep > 0.002 {
            let arc = annular_sector_path(cx, cy, r_inner, r_outer, start_rad, sweep);
            scene.push(DrawCommand::FillPath {
                commands: arc,
                color: *col,
            });
        }

        if let Some(pos) = finite_cursor(state.cursor) {
            let dist = ((pos.x - cx).powi(2) + (pos.y - cy).powi(2)).sqrt();
            if dist.is_finite() && dist >= r_inner && dist <= r_outer {
                hovered = Some((*si, *pi, lbl.clone(), *val, *col, pos));
            }
        }
    }

    // Center KPI text (first/hovered ring value).
    let (center_val, center_lbl) = if let Some((_, _, ref lbl, val, _, _)) = hovered {
        (val, lbl.as_str())
    } else {
        (visible[0].3, visible[0].2.as_str())
    };
    scene.push(DrawCommand::Text(TextCmd {
        content: spec.y_axis.format.format(center_val),
        position: Point::new(cx, cy - 4.0),
        color: palette.text,
        size: 16.0,
        align_x: TextAlignH::Center,
        align_y: TextAlignV::Center,
        bold: true,
    }));
    scene.push(DrawCommand::Text(TextCmd {
        content: center_lbl.to_string(),
        position: Point::new(cx, cy + 13.0),
        color: palette.muted,
        size: 10.0,
        align_x: TextAlignH::Center,
        align_y: TextAlignV::Center,
        bold: false,
    }));

    if spec.show_legend && items.len() > 1 {
        draw_legend(scene, &legend_entries, legend_pos, palette, 12.0);
    }

    if let Some((si, pi, lbl, val, col, pos)) = hovered {
        scene.hovered_click = Some(ChartClickEvent {
            series_index: si,
            series_label: lbl.clone(),
            point_index: pi,
            label: lbl.clone(),
            value: val,
        });
        if spec.show_tooltip {
            draw_tooltip(
                scene,
                pos,
                &lbl,
                &[(
                    col,
                    "Progress".to_string(),
                    format!(
                        "{} / {}",
                        spec.y_axis.format.format(val),
                        spec.y_axis.format.format(max_val)
                    ),
                )],
                palette,
            );
        }
    }
}

fn annular_sector_path(
    cx: f32,
    cy: f32,
    inner_r: f32,
    outer_r: f32,
    start_angle: f32,
    sweep: f32,
) -> Vec<PathCmd> {
    let steps = ((sweep / TAU) * 56.0).ceil().max(6.0) as usize;
    let mut cmds = Vec::with_capacity(steps * 2 + 4);
    for step in 0..=steps {
        let a = start_angle + sweep * (step as f32 / steps as f32);
        let pt = Point::new(cx + a.cos() * outer_r, cy + a.sin() * outer_r);
        if step == 0 {
            cmds.push(PathCmd::MoveTo(pt));
        } else {
            cmds.push(PathCmd::LineTo(pt));
        }
    }
    if inner_r > 0.5 {
        for step in (0..=steps).rev() {
            let a = start_angle + sweep * (step as f32 / steps as f32);
            cmds.push(PathCmd::LineTo(Point::new(
                cx + a.cos() * inner_r,
                cy + a.sin() * inner_r,
            )));
        }
    } else {
        cmds.push(PathCmd::LineTo(Point::new(cx, cy)));
    }
    cmds.push(PathCmd::Close);
    cmds
}

fn finite_cursor(cursor: Option<Point>) -> Option<Point> {
    cursor.filter(|p| p.x.is_finite() && p.y.is_finite())
}

fn normalize_start_rad(deg: f32) -> f32 {
    if !deg.is_finite() {
        return -FRAC_PI_2;
    }
    let rad = f64::from(deg).to_radians();
    if !rad.is_finite() {
        return -FRAC_PI_2;
    }
    let wrapped = rad.rem_euclid(std::f64::consts::TAU);
    if wrapped.is_finite() { wrapped as f32 } else { -FRAC_PI_2 }
}

fn finite_sweep(start_deg: f32, end_deg: f32) -> f32 {
    if !start_deg.is_finite() || !end_deg.is_finite() {
        return TAU;
    }
    let sweep = (f64::from(end_deg) - f64::from(start_deg)).to_radians();
    if !sweep.is_finite() {
        return TAU;
    }
    (sweep as f32).clamp(0.1, TAU)
}

fn wrap_angle_from(ang: f32, start: f32) -> Option<f32> {
    if !ang.is_finite() || !start.is_finite() {
        return None;
    }
    let delta = f64::from(ang) - f64::from(start);
    if !delta.is_finite() {
        return None;
    }
    let wrapped = delta.rem_euclid(std::f64::consts::TAU);
    let result = f64::from(start) + wrapped;
    if result.is_finite() { Some(result as f32) } else { None }
}
