//! Native Iced 0.14 GPU Canvas chart widget supporting Line, Area, Bar, Donut, and Sparkline.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrakiChartKind {
    Line,
    Area,
    Bar,
    Donut,
    Sparkline,
}

#[derive(Debug, Clone)]
pub struct DrakiChartSeries {
    pub label: String,
    pub values: Vec<f32>,
    pub color: iced::Color,
    pub dark_color: iced::Color,
    pub fill_area: bool,
    pub stroke_width: f32,
}

#[derive(Debug, Clone)]
pub struct DrakiChartProgram {
    pub kind: DrakiChartKind,
    pub labels: Vec<String>,
    pub series: Vec<DrakiChartSeries>,
    pub smooth: bool,
    pub show_grid: bool,
    pub show_axes: bool,
    pub show_legend: bool,
    pub show_tooltip: bool,
    pub animate: bool,
    pub donut_ratio: f32,
    pub bar_radius: f32,
}

#[derive(Debug)]
pub struct DrakiChartState {
    last_tick: Option<iced::time::Instant>,
    elapsed: f32,
    last_replay_epoch: u64,
    was_hovered: bool,
    last_reported_snapshot: Option<draki_runtime::chart_debug::LiveChartSnapshot>,
}

impl Default for DrakiChartState {
    fn default() -> Self {
        Self {
            last_tick: None,
            elapsed: 0.0,
            last_replay_epoch: draki_runtime::anim_debug::anim_replay_epoch(),
            was_hovered: false,
            last_reported_snapshot: None,
        }
    }
}

const CHART_ENTRANCE_DURATION_SECS: f32 = 0.65;

fn chart_kind_str(kind: DrakiChartKind) -> &'static str {
    match kind {
        DrakiChartKind::Line => "line",
        DrakiChartKind::Area => "area",
        DrakiChartKind::Bar => "bar",
        DrakiChartKind::Donut => "donut",
        DrakiChartKind::Sparkline => "sparkline",
    }
}

fn color_to_hex(c: iced::Color) -> String {
    let r = (c.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    if c.a < 0.999 {
        let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// Applies a single [`draki_runtime::chart_debug::ChartOverride`] patch onto `program`.
pub fn apply_chart_override(
    program: &DrakiChartProgram,
    ov: &draki_runtime::chart_debug::ChartOverride,
) -> DrakiChartProgram {
    let mut out = program.clone();
    if let Some(v) = ov.show_grid {
        out.show_grid = v;
    }
    if let Some(v) = ov.show_axes {
        out.show_axes = v;
    }
    if let Some(v) = ov.show_legend {
        out.show_legend = v;
    }
    if let Some(v) = ov.show_tooltip {
        out.show_tooltip = v;
    }
    if let Some(v) = ov.smooth {
        out.smooth = v;
    }
    if let Some(v) = ov.animate {
        out.animate = v;
    }
    out
}

/// Resolves the effective chart program after applying any `"__global__"` and per-chart overrides.
pub fn effective_chart_program(
    program: &DrakiChartProgram,
    chart_id: Option<&str>,
) -> DrakiChartProgram {
    let mut out = match draki_runtime::chart_debug::get_chart_override("__global__") {
        Some(global_ov) => apply_chart_override(program, &global_ov),
        None => program.clone(),
    };
    if let Some(id) = chart_id
        && let Some(specific_ov) = draki_runtime::chart_debug::get_chart_override(id)
    {
        out = apply_chart_override(&out, &specific_ov);
    }
    out
}

fn effective_chart_program_cow<'a>(
    program: &'a DrakiChartProgram,
    chart_id: Option<&str>,
) -> std::borrow::Cow<'a, DrakiChartProgram> {
    let global_ov = draki_runtime::chart_debug::get_chart_override("__global__");
    let specific_ov = chart_id.and_then(draki_runtime::chart_debug::get_chart_override);
    if global_ov.is_none() && specific_ov.is_none() {
        return std::borrow::Cow::Borrowed(program);
    }
    let mut out = program.clone();
    if let Some(ov) = global_ov {
        out = apply_chart_override(&out, &ov);
    }
    if let Some(ov) = specific_ov {
        out = apply_chart_override(&out, &ov);
    }
    std::borrow::Cow::Owned(out)
}

/// Computes a serializable [`draki_runtime::chart_debug::LiveChartSnapshot`] with aggregate
/// series statistics (`min`, `max`, `avg`, `sum`) and hex color strings for DevTools inspection.
pub fn build_live_chart_snapshot(
    chart_id: &str,
    program: &DrakiChartProgram,
    is_dark: bool,
) -> draki_runtime::chart_debug::LiveChartSnapshot {
    let series = program
        .series
        .iter()
        .map(|s| {
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            let mut sum = 0.0_f32;
            let mut count = 0usize;
            for &v in &s.values {
                if v.is_finite() {
                    if v < min {
                        min = v;
                    }
                    if v > max {
                        max = v;
                    }
                    sum += v;
                    count += 1;
                }
            }
            let (min, max, avg, sum) = if count == 0 {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                (min, max, sum / count as f32, sum)
            };
            let color = if is_dark { s.dark_color } else { s.color };
            draki_runtime::chart_debug::LiveChartSeries {
                label: s.label.clone(),
                color: color_to_hex(color),
                values: s.values.clone(),
                min,
                max,
                avg,
                sum,
            }
        })
        .collect();

    draki_runtime::chart_debug::LiveChartSnapshot {
        chart_id: chart_id.to_string(),
        chart_type: chart_kind_str(program.kind).to_string(),
        labels: program.labels.clone(),
        series,
        smooth: program.smooth,
        show_grid: program.show_grid,
        show_axes: program.show_axes,
        show_legend: program.show_legend,
        show_tooltip: program.show_tooltip,
        animate: program.animate,
    }
}

fn tick_entrance(animate: bool, state: &mut DrakiChartState, now: iced::time::Instant) -> bool {
    let replay_epoch = draki_runtime::anim_debug::anim_replay_epoch();
    if replay_epoch != state.last_replay_epoch {
        state.last_replay_epoch = replay_epoch;
        state.elapsed = 0.0;
        let scrubbed = draki_runtime::anim_debug::anim_scrub_secs();
        let paused = draki_runtime::anim_debug::is_anim_paused();
        state.last_tick = if animate && !paused && scrubbed.is_none() {
            Some(now)
        } else {
            None
        };
        return animate && !paused && scrubbed.is_none();
    }

    if draki_runtime::anim_debug::anim_scrub_secs().is_some() {
        state.last_tick = None;
        return false;
    }

    if !animate || draki_runtime::anim_debug::is_anim_paused() {
        state.last_tick = None;
        return false;
    }

    let scale = draki_runtime::anim_debug::anim_time_scale();
    if let Some(prev) = state.last_tick {
        state.elapsed += now.saturating_duration_since(prev).as_secs_f32() * scale;
    }
    state.last_tick = Some(now);
    state.elapsed < CHART_ENTRANCE_DURATION_SECS
}

fn entrance_progress(animate: bool, state: &DrakiChartState) -> f32 {
    if !animate {
        return 1.0;
    }
    let elapsed = draki_runtime::anim_debug::anim_scrub_secs().unwrap_or(state.elapsed);
    let t = (elapsed / CHART_ENTRANCE_DURATION_SECS).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// DevTools-instrumented wrapper around [`DrakiChartProgram`] that applies per-chart overrides
/// and reports live series telemetry to `draki_runtime::chart_debug`.
#[derive(Debug, Clone)]
pub struct DrakiDebugChartProgram {
    pub debug_id: String,
    pub inner: DrakiChartProgram,
}

impl DrakiDebugChartProgram {
    pub fn new(debug_id: impl Into<String>, inner: DrakiChartProgram) -> Self {
        Self {
            debug_id: debug_id.into(),
            inner,
        }
    }
}

fn nice_max(raw: f32) -> f32 {
    if raw <= 0.0 || !raw.is_finite() {
        return 10.0;
    }
    let exp = raw.log10().floor();
    let mag = 10.0_f32.powf(exp);
    let norm = raw / mag;
    let nice = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 2.5 {
        2.5
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}

fn fmt_num(v: f32) -> String {
    let abs = v.abs();
    if abs >= 1_000_000.0 {
        format!("{:.1}M", v / 1_000_000.0)
    } else if abs >= 1_000.0 {
        format!("{:.1}k", v / 1_000.0)
    } else if v.fract().abs() < 0.05 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

fn rounded_top_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> iced::widget::canvas::Path {
    let r = r.min(w * 0.5).min(h).max(0.0);
    iced::widget::canvas::Path::new(|b| {
        b.move_to(iced::Point::new(x, y + h));
        b.line_to(iced::Point::new(x, y + r));
        if r > 0.0 {
            b.bezier_curve_to(
                iced::Point::new(x, y),
                iced::Point::new(x, y),
                iced::Point::new(x + r, y),
            );
        }
        b.line_to(iced::Point::new(x + w - r, y));
        if r > 0.0 {
            b.bezier_curve_to(
                iced::Point::new(x + w, y),
                iced::Point::new(x + w, y),
                iced::Point::new(x + w, y + r),
            );
        }
        b.line_to(iced::Point::new(x + w, y + h));
        b.close();
    })
}

fn rounded_box(x: f32, y: f32, w: f32, h: f32, r: f32) -> iced::widget::canvas::Path {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    iced::widget::canvas::Path::new(|b| {
        b.move_to(iced::Point::new(x + r, y));
        b.line_to(iced::Point::new(x + w - r, y));
        b.bezier_curve_to(
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y),
            iced::Point::new(x + w, y + r),
        );
        b.line_to(iced::Point::new(x + w, y + h - r));
        b.bezier_curve_to(
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w, y + h),
            iced::Point::new(x + w - r, y + h),
        );
        b.line_to(iced::Point::new(x + r, y + h));
        b.bezier_curve_to(
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h),
            iced::Point::new(x, y + h - r),
        );
        b.line_to(iced::Point::new(x, y + r));
        b.bezier_curve_to(
            iced::Point::new(x, y),
            iced::Point::new(x, y),
            iced::Point::new(x + r, y),
        );
        b.close();
    })
}

fn draw_tooltip(
    frame: &mut iced::widget::canvas::Frame,
    bounds: iced::Size,
    anchor: iced::Point,
    title: &str,
    rows: &[(iced::Color, String, String)],
    is_dark: bool,
) {
    let bg = if is_dark {
        iced::Color::from_rgba8(24, 24, 27, 0.96)
    } else {
        iced::Color::from_rgba8(255, 255, 255, 0.97)
    };
    let border = if is_dark {
        iced::Color::from_rgb8(63, 63, 70)
    } else {
        iced::Color::from_rgb8(228, 228, 231)
    };
    let fg = if is_dark {
        iced::Color::from_rgb8(244, 244, 245)
    } else {
        iced::Color::from_rgb8(24, 24, 27)
    };
    let muted = if is_dark {
        iced::Color::from_rgb8(161, 161, 170)
    } else {
        iced::Color::from_rgb8(113, 113, 122)
    };
    let max_chars = rows
        .iter()
        .map(|(_, k, v)| k.len() + v.len() + 3)
        .max()
        .unwrap_or(8)
        .max(title.len());
    let card_w = (max_chars as f32 * 6.8 + 28.0).clamp(112.0, 220.0);
    let card_h = 26.0 + rows.len() as f32 * 17.0;
    let tx = if anchor.x + 12.0 + card_w <= bounds.width - 4.0 {
        anchor.x + 12.0
    } else {
        (anchor.x - 12.0 - card_w).max(4.0)
    };
    let ty = (anchor.y - card_h * 0.5).clamp(4.0, (bounds.height - card_h - 4.0).max(4.0));
    let box_path = rounded_box(tx, ty, card_w, card_h, 6.0);
    frame.fill(&box_path, bg);
    frame.stroke(
        &box_path,
        iced::widget::canvas::Stroke::default()
            .with_color(border)
            .with_width(1.0),
    );
    frame.fill_text(iced::widget::canvas::Text {
        content: title.to_string(),
        position: iced::Point::new(tx + 9.0, ty + 6.0),
        color: fg,
        size: 11.0.into(),
        ..Default::default()
    });
    for (i, (col, label, val)) in rows.iter().enumerate() {
        let ry = ty + 23.0 + i as f32 * 17.0;
        let dot = iced::widget::canvas::Path::circle(iced::Point::new(tx + 12.0, ry + 5.5), 3.2);
        frame.fill(&dot, *col);
        frame.fill_text(iced::widget::canvas::Text {
            content: format!("{label}: {val}"),
            position: iced::Point::new(tx + 20.0, ry),
            color: muted,
            size: 10.5.into(),
            ..Default::default()
        });
    }
}

impl DrakiChartProgram {
    fn draw_donut(
        &self,
        frame: &mut iced::widget::canvas::Frame,
        size: iced::Size,
        cursor: Option<iced::Point>,
        is_dark: bool,
        progress: f32,
    ) {
        let palette: [iced::Color; 6] = if is_dark {
            [
                iced::Color::from_rgb8(129, 140, 248),
                iced::Color::from_rgb8(52, 211, 153),
                iced::Color::from_rgb8(251, 191, 36),
                iced::Color::from_rgb8(251, 113, 133),
                iced::Color::from_rgb8(56, 189, 248),
                iced::Color::from_rgb8(167, 139, 250),
            ]
        } else {
            [
                iced::Color::from_rgb8(99, 102, 241),
                iced::Color::from_rgb8(16, 185, 129),
                iced::Color::from_rgb8(245, 158, 11),
                iced::Color::from_rgb8(244, 63, 94),
                iced::Color::from_rgb8(14, 165, 233),
                iced::Color::from_rgb8(139, 92, 246),
            ]
        };
        let slices: Vec<(String, f32, iced::Color)> = if self.series.len() == 1 {
            let s = &self.series[0];
            s.values
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let lbl = self
                        .labels
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| format!("#{}", i + 1));
                    (lbl, v.max(0.0), palette[i % palette.len()])
                })
                .collect()
        } else {
            self.series
                .iter()
                .map(|s| {
                    let sum: f32 = s.values.iter().copied().filter(|v| *v > 0.0).sum();
                    (s.label.clone(), sum, if is_dark { s.dark_color } else { s.color })
                })
                .collect()
        };
        let total: f32 = slices.iter().map(|(_, v, _)| *v).sum();
        if total <= 0.0 {
            return;
        }
        let legend_w = if self.show_legend && size.width > 220.0 {
            126.0
        } else {
            0.0
        };
        let cx = (size.width - legend_w) * 0.5;
        let cy = size.height * 0.5;
        let outer_r = ((size.width - legend_w).min(size.height) * 0.44).max(16.0);
        let inner_r = outer_r * self.donut_ratio.clamp(0.0, 0.9);
        let mut start_angle = -std::f32::consts::FRAC_PI_2;
        let mut hovered: Option<(String, f32, f32, iced::Color, iced::Point)> = None;

        for (lbl, val, col) in &slices {
            let frac = val / total;
            let sweep = frac * std::f32::consts::TAU * progress;
            if sweep <= 0.001 {
                continue;
            }
            let end_angle = start_angle + sweep;
            let mut is_hover = false;
            if self.show_tooltip
                && let Some(pos) = cursor
            {
                let dx = pos.x - cx;
                let dy = pos.y - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist >= inner_r && dist <= outer_r + 6.0 {
                    let mut ang = dy.atan2(dx);
                    while ang < -std::f32::consts::FRAC_PI_2 {
                        ang += std::f32::consts::TAU;
                    }
                    if ang >= start_angle && ang <= end_angle {
                        is_hover = true;
                        hovered = Some((lbl.clone(), *val, frac * 100.0, *col, pos));
                    }
                }
            }
            let r_out = if is_hover { outer_r + 4.0 } else { outer_r };
            let steps = ((sweep / std::f32::consts::TAU) * 48.0).ceil().max(4.0) as usize;
            let slice_path = iced::widget::canvas::Path::new(|b| {
                for step in 0..=steps {
                    let a = start_angle + sweep * (step as f32 / steps as f32);
                    let pt = iced::Point::new(cx + a.cos() * r_out, cy + a.sin() * r_out);
                    if step == 0 {
                        b.move_to(pt);
                    } else {
                        b.line_to(pt);
                    }
                }
                if inner_r > 0.5 {
                    for step in (0..=steps).rev() {
                        let a = start_angle + sweep * (step as f32 / steps as f32);
                        b.line_to(iced::Point::new(
                            cx + a.cos() * inner_r,
                            cy + a.sin() * inner_r,
                        ));
                    }
                } else {
                    b.line_to(iced::Point::new(cx, cy));
                }
                b.close();
            });
            frame.fill(&slice_path, *col);
            start_angle = end_angle;
        }

        if inner_r > 20.0 {
            let fg = if is_dark {
                iced::Color::from_rgb8(244, 244, 245)
            } else {
                iced::Color::from_rgb8(24, 24, 27)
            };
            frame.fill_text(iced::widget::canvas::Text {
                content: fmt_num(total),
                position: iced::Point::new(cx, cy),
                color: fg,
                size: 16.0.into(),
                align_x: iced::alignment::Horizontal::Center.into(),
                align_y: iced::alignment::Vertical::Center,
                ..Default::default()
            });
        }

        if legend_w > 0.0 {
            let muted = if is_dark {
                iced::Color::from_rgb8(161, 161, 170)
            } else {
                iced::Color::from_rgb8(82, 82, 91)
            };
            let lx = size.width - legend_w + 8.0;
            let start_y = (size.height - slices.len() as f32 * 20.0).max(16.0) * 0.5;
            for (i, (lbl, val, col)) in slices.iter().enumerate() {
                let ly = start_y + i as f32 * 20.0;
                frame.fill(
                    &iced::widget::canvas::Path::circle(iced::Point::new(lx + 4.0, ly + 6.0), 3.8),
                    *col,
                );
                frame.fill_text(iced::widget::canvas::Text {
                    content: format!("{lbl} ({})", fmt_num(*val)),
                    position: iced::Point::new(lx + 13.0, ly),
                    color: muted,
                    size: 10.5.into(),
                    ..Default::default()
                });
            }
        }

        if let Some((lbl, val, pct, col, pos)) = hovered {
            draw_tooltip(
                frame,
                size,
                pos,
                &lbl,
                &[(
                    col,
                    "Value".to_string(),
                    format!("{} ({pct:.1}%)", fmt_num(val)),
                )],
                is_dark,
            );
        }
    }

    fn draw_cartesian(
        &self,
        frame: &mut iced::widget::canvas::Frame,
        size: iced::Size,
        cursor: Option<iced::Point>,
        is_dark: bool,
        progress: f32,
    ) {
        let is_spark = self.kind == DrakiChartKind::Sparkline;
        let pad_l = if is_spark {
            3.0
        } else if self.show_axes {
            44.0
        } else {
            12.0
        };
        let pad_r = if is_spark { 3.0 } else { 14.0 };
        let pad_t = if is_spark {
            4.0
        } else if self.show_legend {
            28.0
        } else {
            12.0
        };
        let pad_b = if is_spark {
            4.0
        } else if self.show_axes {
            24.0
        } else {
            10.0
        };
        let plot_w = (size.width - pad_l - pad_r).max(10.0);
        let plot_h = (size.height - pad_t - pad_b).max(10.0);
        let n_points = self.series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        if n_points == 0 {
            return;
        }
        let raw_max = self
            .series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .fold(0.0_f32, f32::max);
        let y_max = nice_max(raw_max);
        let grid_col = if is_dark {
            iced::Color::from_rgba8(255, 255, 255, 0.08)
        } else {
            iced::Color::from_rgba8(24, 24, 27, 0.08)
        };
        let axis_col = if is_dark {
            iced::Color::from_rgb8(161, 161, 170)
        } else {
            iced::Color::from_rgb8(113, 113, 122)
        };

        if self.show_grid {
            for tick in 0..=4 {
                let frac = tick as f32 / 4.0;
                let gy = pad_t + plot_h * (1.0 - frac);
                let line = iced::widget::canvas::Path::line(
                    iced::Point::new(pad_l, gy),
                    iced::Point::new(pad_l + plot_w, gy),
                );
                frame.stroke(
                    &line,
                    iced::widget::canvas::Stroke::default()
                        .with_color(grid_col)
                        .with_width(1.0),
                );
                if self.show_axes {
                    frame.fill_text(iced::widget::canvas::Text {
                        content: fmt_num(y_max * frac),
                        position: iced::Point::new(pad_l - 6.0, gy),
                        color: axis_col,
                        size: 10.0.into(),
                        align_x: iced::alignment::Horizontal::Right.into(),
                        align_y: iced::alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }
        }

        if self.show_legend && !is_spark {
            let mut lx = pad_l;
            for s in &self.series {
                let col = if is_dark { s.dark_color } else { s.color };
                frame.fill(
                    &iced::widget::canvas::Path::circle(iced::Point::new(lx + 4.0, 12.0), 3.6),
                    col,
                );
                frame.fill_text(iced::widget::canvas::Text {
                    content: s.label.clone(),
                    position: iced::Point::new(lx + 12.0, 6.0),
                    color: axis_col,
                    size: 11.0.into(),
                    ..Default::default()
                });
                lx += s.label.len() as f32 * 6.8 + 28.0;
            }
        }

        let x_for = |i: usize| -> f32 {
            if self.kind == DrakiChartKind::Bar {
                pad_l + (i as f32 + 0.5) * (plot_w / n_points as f32)
            } else if n_points <= 1 {
                pad_l + plot_w * 0.5
            } else {
                pad_l + (i as f32 / (n_points - 1) as f32) * plot_w
            }
        };
        let y_for = |v: f32| -> f32 {
            let norm = (v.max(0.0) / y_max).clamp(0.0, 1.0) * progress;
            pad_t + plot_h * (1.0 - norm)
        };

        if self.show_axes && !self.labels.is_empty() {
            let step = ((n_points as f32 * 56.0) / plot_w).ceil().max(1.0) as usize;
            for (i, lbl) in self.labels.iter().take(n_points).enumerate() {
                if i % step == 0 || i == n_points - 1 {
                    frame.fill_text(iced::widget::canvas::Text {
                        content: lbl.clone(),
                        position: iced::Point::new(x_for(i), pad_t + plot_h + 12.0),
                        color: axis_col,
                        size: 10.0.into(),
                        align_x: iced::alignment::Horizontal::Center.into(),
                        align_y: iced::alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }
        }

        let hover_idx: Option<(usize, iced::Point)> = if self.show_tooltip {
            cursor.and_then(|pos| {
                if pos.x >= pad_l - 8.0
                    && pos.x <= pad_l + plot_w + 8.0
                    && pos.y >= pad_t - 6.0
                    && pos.y <= pad_t + plot_h + 6.0
                {
                    let idx = if self.kind == DrakiChartKind::Bar {
                        (((pos.x - pad_l) / plot_w) * n_points as f32)
                            .floor()
                            .clamp(0.0, (n_points - 1) as f32) as usize
                    } else if n_points <= 1 {
                        0
                    } else {
                        (((pos.x - pad_l) / plot_w) * (n_points - 1) as f32)
                            .round()
                            .clamp(0.0, (n_points - 1) as f32) as usize
                    };
                    Some((idx, pos))
                } else {
                    None
                }
            })
        } else {
            None
        };

        if self.kind == DrakiChartKind::Bar {
            let group_w = (plot_w / n_points as f32) * 0.72;
            let s_count = self.series.len().max(1) as f32;
            let gap = if self.series.len() > 1 { 3.0 } else { 0.0 };
            let bar_w = ((group_w - gap * (s_count - 1.0)) / s_count).max(4.0);
            let base_y = pad_t + plot_h;
            for (si, s) in self.series.iter().enumerate() {
                let base_col = if is_dark { s.dark_color } else { s.color };
                for (i, &val) in s.values.iter().take(n_points).enumerate() {
                    let gx = x_for(i) - group_w * 0.5 + si as f32 * (bar_w + gap);
                    let ty = y_for(val);
                    let bh = (base_y - ty).max(1.0);
                    let col = if hover_idx.is_some_and(|(hi, _)| hi == i) {
                        base_col
                    } else {
                        base_col.scale_alpha(0.86)
                    };
                    frame.fill(&rounded_top_rect(gx, ty, bar_w, bh, self.bar_radius), col);
                }
            }
        } else {
            let base_y = pad_t + plot_h;
            for s in &self.series {
                let pts: Vec<iced::Point> = s
                    .values
                    .iter()
                    .take(n_points)
                    .enumerate()
                    .map(|(i, &v)| iced::Point::new(x_for(i), y_for(v)))
                    .collect();
                if pts.is_empty() {
                    continue;
                }
                let col = if is_dark { s.dark_color } else { s.color };
                let build_curve = |b: &mut iced::widget::canvas::path::Builder| {
                    b.move_to(pts[0]);
                    if self.smooth && pts.len() > 2 {
                        for i in 0..pts.len() - 1 {
                            let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
                            let p1 = pts[i];
                            let p2 = pts[i + 1];
                            let p3 = if i + 2 < pts.len() { pts[i + 2] } else { p2 };
                            let c1 = iced::Point::new(
                                p1.x + (p2.x - p0.x) / 6.0,
                                (p1.y + (p2.y - p0.y) / 6.0).clamp(pad_t, base_y),
                            );
                            let c2 = iced::Point::new(
                                p2.x - (p3.x - p1.x) / 6.0,
                                (p2.y - (p3.y - p1.y) / 6.0).clamp(pad_t, base_y),
                            );
                            b.bezier_curve_to(c1, c2, p2);
                        }
                    } else {
                        for &p in &pts[1..] {
                            b.line_to(p);
                        }
                    }
                };
                if s.fill_area || self.kind == DrakiChartKind::Area {
                    let area_path = iced::widget::canvas::Path::new(|b| {
                        build_curve(b);
                        if let Some(last) = pts.last() {
                            b.line_to(iced::Point::new(last.x, base_y));
                        }
                        b.line_to(iced::Point::new(pts[0].x, base_y));
                        b.close();
                    });
                    frame.fill(&area_path, col.scale_alpha(0.18));
                }
                let stroke_path = iced::widget::canvas::Path::new(build_curve);
                frame.stroke(
                    &stroke_path,
                    iced::widget::canvas::Stroke::default()
                        .with_color(col)
                        .with_width(s.stroke_width)
                        .with_line_cap(iced::widget::canvas::LineCap::Round)
                        .with_line_join(iced::widget::canvas::LineJoin::Round),
                );
            }
        }

        if let Some((hi, pos)) = hover_idx {
            let hx = x_for(hi);
            let guide = iced::widget::canvas::Path::line(
                iced::Point::new(hx, pad_t),
                iced::Point::new(hx, pad_t + plot_h),
            );
            frame.stroke(
                &guide,
                iced::widget::canvas::Stroke::default()
                    .with_color(axis_col.scale_alpha(0.35))
                    .with_width(1.0),
            );
            let mut rows = Vec::new();
            let ring_bg = if is_dark {
                iced::Color::from_rgb8(24, 24, 27)
            } else {
                iced::Color::WHITE
            };
            for s in &self.series {
                if let Some(&val) = s.values.get(hi) {
                    let col = if is_dark { s.dark_color } else { s.color };
                    if self.kind != DrakiChartKind::Bar {
                        let pt = iced::Point::new(hx, y_for(val));
                        frame.fill(&iced::widget::canvas::Path::circle(pt, 5.2), ring_bg);
                        frame.fill(&iced::widget::canvas::Path::circle(pt, 3.4), col);
                    }
                    rows.push((col, s.label.clone(), fmt_num(val)));
                }
            }
            let title = self
                .labels
                .get(hi)
                .cloned()
                .unwrap_or_else(|| format!("#{}", hi + 1));
            draw_tooltip(frame, size, pos, &title, &rows, is_dark);
        }
    }
}

impl DrakiChartProgram {
    fn update_with_id<Message>(
        &self,
        chart_id: Option<&str>,
        state: &mut DrakiChartState,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        let effective = effective_chart_program_cow(self, chart_id);
        match event {
            iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(now)) => {
                if let Some(id) = chart_id {
                    let snapshot = build_live_chart_snapshot(id, &effective, false);
                    if state.last_reported_snapshot.as_ref() != Some(&snapshot) {
                        draki_runtime::chart_debug::report_live_chart(snapshot.clone());
                        state.last_reported_snapshot = Some(snapshot);
                    }
                }
                if tick_entrance(effective.animate, state, *now) {
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            iced::widget::canvas::Event::Mouse(
                iced::mouse::Event::CursorMoved { .. } | iced::mouse::Event::CursorLeft,
            ) if effective.show_tooltip => {
                let is_over = cursor.is_over(bounds);
                if is_over || state.was_hovered {
                    state.was_hovered = is_over;
                    return Some(iced::widget::canvas::Action::request_redraw());
                }
                None
            }
            _ => None,
        }
    }

    fn draw_with_id(
        &self,
        chart_id: Option<&str>,
        state: &DrakiChartState,
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        let effective = effective_chart_program_cow(self, chart_id);
        let mut frame = iced::widget::canvas::Frame::new(renderer, bounds.size());
        let is_dark = theme.extended_palette().is_dark;
        let progress = entrance_progress(effective.animate, state);
        let rel_cursor = cursor.position_in(bounds);
        match effective.kind {
            DrakiChartKind::Donut => {
                effective.draw_donut(&mut frame, bounds.size(), rel_cursor, is_dark, progress)
            }
            _ => effective.draw_cartesian(&mut frame, bounds.size(), rel_cursor, is_dark, progress),
        }
        vec![frame.into_geometry()]
    }
}

impl<Message> iced::widget::canvas::Program<Message> for DrakiChartProgram {
    type State = DrakiChartState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        self.update_with_id(None, state, event, bounds, cursor)
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        self.draw_with_id(None, state, renderer, theme, bounds, cursor)
    }
}

impl<Message> iced::widget::canvas::Program<Message> for DrakiDebugChartProgram {
    type State = DrakiChartState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        self.inner
            .update_with_id(Some(&self.debug_id), state, event, bounds, cursor)
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        theme: &iced::Theme,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        self.inner
            .draw_with_id(Some(&self.debug_id), state, renderer, theme, bounds, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sample_program() -> DrakiChartProgram {
        DrakiChartProgram {
            kind: DrakiChartKind::Line,
            labels: vec!["Mon".into(), "Tue".into(), "Wed".into()],
            series: vec![
                DrakiChartSeries {
                    label: "Revenue".into(),
                    values: vec![10.0, 20.0, 30.0],
                    color: iced::Color::from_rgb8(56, 189, 248),
                    dark_color: iced::Color::from_rgb8(125, 211, 252),
                    fill_area: false,
                    stroke_width: 2.0,
                },
                DrakiChartSeries {
                    label: "Empty".into(),
                    values: vec![],
                    color: iced::Color::from_rgba8(244, 63, 94, 0.5),
                    dark_color: iced::Color::from_rgba8(251, 113, 133, 0.5),
                    fill_area: true,
                    stroke_width: 1.5,
                },
            ],
            smooth: true,
            show_grid: true,
            show_axes: true,
            show_legend: false,
            show_tooltip: true,
            animate: true,
            donut_ratio: 0.62,
            bar_radius: 4.0,
        }
    }

    #[test]
    fn nice_max_and_number_formatting() {
        assert_eq!(nice_max(0.0), 10.0);
        assert_eq!(nice_max(-5.0), 10.0);
        assert_eq!(nice_max(f32::NAN), 10.0);
        assert_eq!(nice_max(f32::INFINITY), 10.0);
        assert_eq!(nice_max(10.0), 10.0);
        assert!((nice_max(0.04) - 0.05).abs() < 1e-6);
        assert_eq!(nice_max(7.3), 10.0);
        assert_eq!(nice_max(18.0), 20.0);
        assert_eq!(nice_max(42.0), 50.0);
        assert_eq!(nice_max(230.0), 250.0);

        assert_eq!(fmt_num(0.0), "0");
        assert_eq!(fmt_num(42.0), "42");
        assert_eq!(fmt_num(42.4), "42.4");
        assert_eq!(fmt_num(1_500.0), "1.5k");
        assert_eq!(fmt_num(-1_500.0), "-1.5k");
        assert_eq!(fmt_num(2_400_000.0), "2.4M");
    }

    #[test]
    fn effective_chart_program_applies_global_and_per_chart_overrides() {
        let _guard = crate::test_support::ChartDebugGuard::lock();
        let base = sample_program();

        draki_runtime::chart_debug::set_chart_override(
            "__global__".into(),
            draki_runtime::chart_debug::ChartOverride {
                show_grid: Some(false),
                show_legend: Some(true),
                ..Default::default()
            },
        );
        draki_runtime::chart_debug::set_chart_override(
            "page:Home#5".into(),
            draki_runtime::chart_debug::ChartOverride {
                show_grid: Some(true),
                smooth: Some(false),
                animate: Some(false),
                ..Default::default()
            },
        );

        let global_only = effective_chart_program(&base, None);
        assert!(!global_only.show_grid);
        assert!(global_only.show_legend);
        assert!(global_only.smooth);
        assert!(global_only.animate);

        // Per-chart override wins over global override on conflicting fields.
        let specific = effective_chart_program(&base, Some("page:Home#5"));
        assert!(specific.show_grid);
        assert!(specific.show_legend);
        assert!(!specific.smooth);
        assert!(!specific.animate);
    }

    #[test]
    fn build_live_chart_snapshot_computes_stats_and_hex_colors() {
        let prog = sample_program();
        let light = build_live_chart_snapshot("page:Home#5", &prog, false);
        assert_eq!(light.chart_id, "page:Home#5");
        assert_eq!(light.chart_type, "line");
        assert_eq!(light.labels, vec!["Mon", "Tue", "Wed"]);
        assert_eq!(light.series.len(), 2);

        let rev = &light.series[0];
        assert_eq!(rev.label, "Revenue");
        assert_eq!(rev.color, "#38bdf8");
        assert!((rev.min - 10.0).abs() < 1e-5);
        assert!((rev.max - 30.0).abs() < 1e-5);
        assert!((rev.avg - 20.0).abs() < 1e-5);
        assert!((rev.sum - 60.0).abs() < 1e-5);

        let empty = &light.series[1];
        assert_eq!(empty.color, "#f43f5e80");
        assert_eq!((empty.min, empty.max, empty.avg, empty.sum), (0.0, 0.0, 0.0, 0.0));

        let dark = build_live_chart_snapshot("page:Home#5", &prog, true);
        assert_eq!(dark.series[0].color, "#7dd3fc");
    }

    #[test]
    fn chart_entrance_and_debug_wrapper_respect_anim_debug_and_report_live_snapshot() {
        let _anim_guard = crate::test_support::AnimDebugGuard::lock();
        let _chart_guard = crate::test_support::ChartDebugGuard::lock();

        let t0 = iced::time::Instant::now();
        let mut state = DrakiChartState::default();

        // 0.5x time scale halves entrance progression rate.
        draki_runtime::anim_debug::set_anim_time_scale(0.5);
        assert!(tick_entrance(true, &mut state, t0));
        assert!(tick_entrance(true, &mut state, t0 + Duration::from_millis(650)));
        assert!((state.elapsed - 0.325).abs() < 1e-4);
        let mid_progress = entrance_progress(true, &state);
        assert!((mid_progress - 0.875).abs() < 1e-3);

        // Pause freezes elapsed progress.
        draki_runtime::anim_debug::set_anim_paused(true);
        assert!(!tick_entrance(true, &mut state, t0 + Duration::from_millis(1650)));
        assert!((state.elapsed - 0.325).abs() < 1e-4);

        // Scrub deterministically overrides progress.
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.0));
        assert!((entrance_progress(true, &state) - 0.0).abs() < 1e-5);
        draki_runtime::anim_debug::set_anim_scrub_secs(Some(0.65));
        assert!((entrance_progress(true, &state) - 1.0).abs() < 1e-5);

        // Clear scrub, unpause, replay resets elapsed to 0.
        draki_runtime::anim_debug::set_anim_scrub_secs(None);
        draki_runtime::anim_debug::set_anim_paused(false);
        draki_runtime::anim_debug::set_anim_time_scale(1.0);
        draki_runtime::anim_debug::trigger_anim_replay();
        assert!(tick_entrance(true, &mut state, t0 + Duration::from_millis(2000)));
        assert!((state.elapsed - 0.0).abs() < 1e-5);
        assert!(!tick_entrance(true, &mut state, t0 + Duration::from_millis(2700)));
        assert!((entrance_progress(true, &state) - 1.0).abs() < 1e-5);

        // DrakiDebugChartProgram reports live snapshot on RedrawRequested.
        let debug_prog = DrakiDebugChartProgram::new("page:Dash#3", sample_program());
        let mut dbg_state = DrakiChartState::default();
        let ev = iced::widget::canvas::Event::Window(iced::window::Event::RedrawRequested(t0));
        let action: Option<iced::widget::canvas::Action<()>> =
            iced::widget::canvas::Program::update(
                &debug_prog,
                &mut dbg_state,
                &ev,
                iced::Rectangle::with_size(iced::Size::new(300.0, 200.0)),
                iced::mouse::Cursor::Unavailable,
            );
        assert!(action.is_some());
        let live = draki_runtime::chart_debug::live_charts();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].chart_id, "page:Dash#3");
        assert_eq!(live[0].series[0].sum, 60.0);
    }
}
