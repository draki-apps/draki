//! Polar & radial chart renderers: Donut/Pie, Radar (Spider), and Radial Gauge / Progress Rings.

use std::borrow::Cow;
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

    if spec.series.is_empty() || values.is_empty() {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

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
                let sum_f64: f64 = values
                    .get(si)
                    .map(|vals| {
                        vals.iter()
                            .copied()
                            .filter(|v| v.is_finite() && *v > 0.0)
                            .map(f64::from)
                            .sum()
                    })
                    .unwrap_or(0.0);
                let sum = if sum_f64 >= f64::from(f32::MAX) {
                    f32::MAX
                } else if sum_f64.is_finite() && sum_f64 > 0.0 {
                    sum_f64 as f32
                } else {
                    0.0
                };
                (si, si, s.label.clone(), sum, s.resolved_color(is_dark))
            })
            .collect()
    };

    let legend_pos = if spec.legend_position == LegendPosition::Top && scene.size.width > 240.0 {
        LegendPosition::Right
    } else {
        spec.legend_position
    };

    let legend_entries: Vec<LegendEntry<'_>> = if spec.show_legend {
        raw_slices
            .iter()
            .enumerate()
            .map(|(idx, (_, _, lbl, val, col))| {
                let hidden = state.is_series_hidden(idx);
                let mut label = String::with_capacity(lbl.len() + 16);
                label.push_str(lbl);
                label.push_str(" (");
                spec.y_axis.format.format_into(&mut label, *val);
                label.push(')');
                LegendEntry {
                    series_index: idx,
                    label: Cow::Owned(label),
                    color: *col,
                    hidden,
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let legend_insets = if spec.show_legend {
        measure_legend(&legend_entries, legend_pos, scene.size)
    } else {
        Default::default()
    };

    let mut active_slices = raw_slices;
    let mut slice_idx = 0usize;
    active_slices.retain(|_| {
        let keep = !state.is_series_hidden(slice_idx);
        slice_idx += 1;
        keep
    });

    let total_f64: f64 = active_slices
        .iter()
        .map(|(_, _, _, v, _)| f64::from(*v))
        .sum();
    if !total_f64.is_finite() || total_f64 <= 0.0 {
        if spec.show_legend {
            draw_legend(scene, legend_entries, legend_pos, palette, 12.0);
        }
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }
    let total_display = if total_f64 >= f64::from(f32::MAX) {
        f32::MAX
    } else {
        total_f64 as f32
    };

    scene
        .commands
        .reserve(active_slices.len() * 2 + legend_entries.len() * 2 + 16);

    let avail_w = (scene.size.width - legend_insets.left - legend_insets.right).max(32.0);
    let avail_h = (scene.size.height - legend_insets.top - legend_insets.bottom).max(32.0);
    let cx = legend_insets.left + avail_w * 0.5;
    let cy = legend_insets.top + avail_h * 0.5;
    let outer_r = (avail_w.min(avail_h) * (if spec.show_values { 0.37 } else { 0.44 })).max(16.0);
    let donut_ratio = if spec.donut_ratio.is_finite() {
        spec.donut_ratio.clamp(0.0, 0.9)
    } else {
        0.62
    };
    let inner_r = outer_r * donut_ratio;

    let full_start = normalize_start_rad(spec.start_angle_deg);
    let full_sweep = finite_sweep(spec.start_angle_deg, spec.end_angle_deg);

    // Precompute polar hit test once outside the slice loop (zero `sqrt()`, single `atan2`).
    let cursor_polar = finite_cursor(rctx.cursor).and_then(|pos| {
        let dx = pos.x - cx;
        let dy = pos.y - cy;
        let r_sq = dx * dx + dy * dy;
        let min_r_sq = inner_r * inner_r;
        let max_r = outer_r + 8.0;
        let max_r_sq = max_r * max_r;
        if r_sq.is_finite() && r_sq >= min_r_sq && r_sq <= max_r_sq {
            wrap_angle_from(dy.atan2(dx), full_start).map(|ang| (pos, ang))
        } else {
            None
        }
    });

    let mut cur_angle = full_start;
    let mut hovered: Option<(usize, usize, String, f32, f32, ChartColor, Point)> = None;

    for (si, pi, lbl, val, col) in &active_slices {
        let frac = ((f64::from(*val) / total_f64) as f32).clamp(0.0, 1.0);
        let sweep = frac * full_sweep * progress;
        if !sweep.is_finite() || sweep <= 0.001 {
            continue;
        }
        let end_angle = cur_angle + sweep;
        let mut is_hover = false;

        if hovered.is_none()
            && let Some((pos, ang)) = cursor_polar
            && ang >= cur_angle
            && ang <= end_angle
        {
            is_hover = true;
            hovered = Some((*si, *pi, lbl.clone(), *val, frac * 100.0, *col, pos));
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
            (
                spec.y_axis.format.format(total_display),
                "Total".to_string(),
            )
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
        draw_legend(scene, legend_entries, legend_pos, palette, 12.0);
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
        .max(values.iter().map(|v| v.len()).max().unwrap_or(0));
    if spec.series.is_empty() || n_axes < 3 {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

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

    if visible_indices.is_empty() {
        if spec.show_legend {
            draw_legend(scene, legend_entries, spec.legend_position, palette, 12.0);
        }
        draw_empty_state(scene, palette, Some("All series hidden"));
        return;
    }

    let raw_max = visible_indices
        .iter()
        .flat_map(|&si| values[si].iter().copied())
        .filter(|v| v.is_finite())
        .fold(0.0_f32, f32::max);
    let max_val = spec
        .y_axis
        .max
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or_else(|| nice_max(raw_max))
        .max(1e-4);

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
    let max_hover_r = radius + 24.0;
    let max_hover_r_sq = max_hover_r * max_hover_r;
    let hovered_axis = finite_cursor(rctx.cursor).and_then(|pos| {
        let dx = pos.x - cx;
        let dy = pos.y - cy;
        let r_sq = dx * dx + dy * dy;
        if r_sq.is_finite() && r_sq <= max_hover_r_sq {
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
        let stroke_w = if ser.stroke_width.is_finite() && ser.stroke_width >= 0.0 {
            ser.stroke_width
        } else {
            2.0
        };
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
            stroke: StrokeStyle::solid(col, stroke_w),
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
        draw_legend(scene, legend_entries, spec.legend_position, palette, 12.0);
    }

    if let Some((hi, pos)) = hovered_axis {
        let title = spec
            .labels
            .get(hi)
            .cloned()
            .unwrap_or_else(|| format!("Axis {}", hi + 1));
        let spoke_angle = angle_for(hi);
        let mut rows = Vec::new();
        let mut best_click: Option<(f32, ChartClickEvent)> = None;
        for &si in &visible_indices {
            let ser = &spec.series[si];
            let Some(&v) = values[si].get(hi) else {
                continue;
            };
            if !v.is_finite() {
                continue;
            }
            let col = ser.resolved_color(is_dark);
            rows.push((col, ser.label.clone(), spec.y_axis.format.format(v)));
            let frac = (v.max(0.0) / max_val).clamp(0.0, 1.0) * progress;
            let vx = cx + spoke_angle.cos() * radius * frac;
            let vy = cy + spoke_angle.sin() * radius * frac;
            let dx = pos.x - vx;
            let dy = pos.y - vy;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq.is_finite() && best_click.as_ref().is_none_or(|(d, _)| dist_sq < *d) {
                best_click = Some((
                    dist_sq,
                    ChartClickEvent {
                        series_index: si,
                        series_label: ser.label.clone(),
                        point_index: hi,
                        label: title.clone(),
                        value: v,
                    },
                ));
            }
        }
        if let Some((_, ev)) = best_click {
            scene.hovered_click = Some(ev);
        }
        if spec.show_tooltip && !rows.is_empty() {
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

    if spec.series.is_empty() || values.is_empty() {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    // Each series (or each point of a single series) becomes a concentric progress ring.
    let single = spec.series.len() == 1;
    let items: Vec<(usize, usize, String, f32, ChartColor, bool)> = if single {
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
                        let is_finite = v.is_finite();
                        let val = if is_finite { v.max(0.0) } else { 0.0 };
                        (0, i, lbl, val, col, is_finite)
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        spec.series
            .iter()
            .enumerate()
            .map(|(si, s)| {
                let raw_opt = values.get(si).and_then(|v| v.first()).copied();
                let is_finite = raw_opt.is_some_and(f32::is_finite);
                let val = raw_opt
                    .filter(|v| v.is_finite())
                    .map_or(0.0, |v| v.max(0.0));
                (
                    si,
                    0,
                    s.label.clone(),
                    val,
                    s.resolved_color(is_dark),
                    is_finite,
                )
            })
            .collect()
    };

    if items.is_empty() {
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let show_radial_legend = spec.show_legend && items.len() > 1;
    let legend_entries: Vec<LegendEntry<'_>> = if show_radial_legend {
        items
            .iter()
            .enumerate()
            .map(|(idx, (si, _, lbl, val, col, _))| {
                let series_index = if single { idx } else { *si };
                let mut label = String::with_capacity(lbl.len() + 16);
                label.push_str(lbl);
                label.push_str(" (");
                spec.y_axis.format.format_into(&mut label, *val);
                label.push(')');
                LegendEntry {
                    series_index,
                    label: Cow::Owned(label),
                    color: *col,
                    hidden: state.is_series_hidden(series_index),
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut visible = items;
    let mut item_idx = 0usize;
    visible.retain(|(si, _, _, _, _, _)| {
        let keep = if single {
            !state.is_series_hidden(item_idx)
        } else {
            !state.is_series_hidden(*si)
        };
        item_idx += 1;
        keep
    });
    let legend_pos = if spec.legend_position == LegendPosition::Top && scene.size.width > 240.0 {
        LegendPosition::Right
    } else {
        spec.legend_position
    };
    let legend_insets = if show_radial_legend {
        measure_legend(&legend_entries, legend_pos, scene.size)
    } else {
        Default::default()
    };

    if visible.is_empty() || !visible.iter().any(|item| item.5) {
        if show_radial_legend {
            draw_legend(scene, legend_entries, legend_pos, palette, 12.0);
        }
        draw_empty_state(scene, palette, spec.empty_text.as_deref());
        return;
    }

    let max_val = spec
        .y_axis
        .max
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(100.0)
        .max(1e-4);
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
    let donut_ratio = if spec.donut_ratio.is_finite() {
        spec.donut_ratio.clamp(0.25, 0.82)
    } else {
        0.62
    };
    let min_r = max_r * donut_ratio;
    let count = visible.len() as f32;
    let gap = if visible.len() > 1 { 5.0 } else { 0.0 };
    let ring_w = (((max_r - min_r) - gap * (count - 1.0)) / count).clamp(6.0, 18.0);

    let start_rad = normalize_start_rad(spec.start_angle_deg);
    let full_sweep = finite_sweep(spec.start_angle_deg, spec.end_angle_deg);

    // Check both radial distance and polar angle so partial-arc / semi-circle gauges
    // never falsely hit-test in their open sector.
    let cursor_polar = finite_cursor(rctx.cursor).and_then(|pos| {
        let dx = pos.x - cx;
        let dy = pos.y - cy;
        let r_sq = dx * dx + dy * dy;
        if !r_sq.is_finite() {
            return None;
        }
        let ang = wrap_angle_from(dy.atan2(dx), start_rad)?;
        if ang <= start_rad + full_sweep {
            Some((pos, r_sq))
        } else {
            None
        }
    });

    let mut hovered: Option<(usize, usize, String, f32, ChartColor, Point)> = None;

    for (idx, (si, pi, lbl, val, col, is_finite)) in visible.iter().enumerate() {
        let r_outer = max_r - idx as f32 * (ring_w + gap);
        let r_inner = (r_outer - ring_w).max(6.0);

        // Background track ring.
        let track = annular_sector_path(cx, cy, r_inner, r_outer, start_rad, full_sweep);
        scene.push(DrawCommand::FillPath {
            commands: track,
            color: palette.track_bg,
        });

        let frac = if *is_finite && val.is_finite() && max_val.is_finite() {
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

        if *is_finite
            && hovered.is_none()
            && let Some((pos, r_sq)) = cursor_polar
            && r_sq >= r_inner * r_inner
            && r_sq <= r_outer * r_outer
        {
            hovered = Some((*si, *pi, lbl.clone(), *val, *col, pos));
        }
    }

    // Center KPI text (first finite/hovered ring value).
    let (center_val, center_lbl) = if let Some((_, _, ref lbl, val, _, _)) = hovered {
        (val, lbl.as_str())
    } else {
        let first_finite = visible.iter().find(|item| item.5).unwrap_or(&visible[0]);
        (first_finite.3, first_finite.2.as_str())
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

    if show_radial_legend {
        draw_legend(scene, legend_entries, legend_pos, palette, 12.0);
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
    let has_inner = inner_r > 0.5;
    let cap = if has_inner {
        (steps + 1) * 2 + 1
    } else {
        steps + 3
    };
    let mut cmds = Vec::with_capacity(cap);
    let inv_steps = 1.0 / steps as f32;
    let mut unit_buf = [(0.0_f32, 0.0_f32); 64];
    let use_buf = has_inner && steps < unit_buf.len();

    if use_buf {
        for (step, slot) in unit_buf.iter_mut().take(steps + 1).enumerate() {
            let a = start_angle + sweep * (step as f32 * inv_steps);
            let (sin_a, cos_a) = a.sin_cos();
            *slot = (cos_a, sin_a);
            let pt = Point::new(cx + cos_a * outer_r, cy + sin_a * outer_r);
            if step == 0 {
                cmds.push(PathCmd::MoveTo(pt));
            } else {
                cmds.push(PathCmd::LineTo(pt));
            }
        }
        for &(cos_a, sin_a) in unit_buf[..=steps].iter().rev() {
            cmds.push(PathCmd::LineTo(Point::new(
                cx + cos_a * inner_r,
                cy + sin_a * inner_r,
            )));
        }
    } else {
        for step in 0..=steps {
            let a = start_angle + sweep * (step as f32 * inv_steps);
            let (sin_a, cos_a) = a.sin_cos();
            let pt = Point::new(cx + cos_a * outer_r, cy + sin_a * outer_r);
            if step == 0 {
                cmds.push(PathCmd::MoveTo(pt));
            } else {
                cmds.push(PathCmd::LineTo(pt));
            }
        }
        if has_inner {
            for step in (0..=steps).rev() {
                let a = start_angle + sweep * (step as f32 * inv_steps);
                let (sin_a, cos_a) = a.sin_cos();
                cmds.push(PathCmd::LineTo(Point::new(
                    cx + cos_a * inner_r,
                    cy + sin_a * inner_r,
                )));
            }
        } else {
            cmds.push(PathCmd::LineTo(Point::new(cx, cy)));
        }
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
    if wrapped.is_finite() {
        wrapped as f32
    } else {
        -FRAC_PI_2
    }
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
    if result.is_finite() {
        Some(result as f32)
    } else {
        None
    }
}
