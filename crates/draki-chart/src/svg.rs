//! Engine-agnostic SVG serializer for [`ChartScene`] (headless testing & export).

use std::fmt::{self, Write as _};

use crate::scene::{ChartScene, DrawCommand, PathCmd, TextAlignH, TextAlignV};
use crate::spec::ChartColor;

struct CssRgba(ChartColor);

impl fmt::Display for CssRgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = (finite_unit(self.0.r, 0.0) * 255.0).round() as u8;
        let g = (finite_unit(self.0.g, 0.0) * 255.0).round() as u8;
        let b = (finite_unit(self.0.b, 0.0) * 255.0).round() as u8;
        let a = finite_unit(self.0.a, 1.0);
        if a < 0.999 {
            write!(f, "rgba({r},{g},{b},{a:.3})")
        } else {
            write!(f, "rgb({r},{g},{b})")
        }
    }
}

/// Serializes a rendered [`ChartScene`] display list into a standalone SVG 1.1 document.
pub fn scene_to_svg(scene: &ChartScene) -> String {
    let w = svg_num(scene.size.width).max(1.0);
    let h = svg_num(scene.size.height).max(1.0);

    let mut has_clips = false;
    let mut est_bytes = 128usize;
    for cmd in &scene.commands {
        match cmd {
            DrawCommand::PushClip(_) => {
                has_clips = true;
                est_bytes += 140;
            }
            DrawCommand::PopClip => {
                est_bytes += 4;
            }
            DrawCommand::FillPath { commands, .. } => {
                est_bytes += 64 + estimate_path_bytes(commands);
            }
            DrawCommand::StrokePath { commands, .. } => {
                est_bytes += 144 + estimate_path_bytes(commands);
            }
            DrawCommand::Text(t) => {
                est_bytes += 176 + t.content.len();
            }
            _ => {
                est_bytes += 112;
            }
        }
    }

    let mut out = String::with_capacity(est_bytes);
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.1} {h:.1}" width="{w:.1}" height="{h:.1}">"#
    );

    if has_clips {
        out.push_str("<defs>");
        let mut def_clip_id = 0usize;
        for cmd in &scene.commands {
            if let DrawCommand::PushClip(rect) = cmd {
                let _ = write!(out, r#"<clipPath id="draki-clip-{def_clip_id}"><rect x=""#);
                push_fixed2(&mut out, rect.x);
                out.push_str(r#"" y=""#);
                push_fixed2(&mut out, rect.y);
                out.push_str(r#"" width=""#);
                push_fixed2(&mut out, rect.width);
                out.push_str(r#"" height=""#);
                push_fixed2(&mut out, rect.height);
                out.push_str(r#""/></clipPath>"#);
                def_clip_id += 1;
            }
        }
        out.push_str("</defs>");
    }

    let mut clip_id = 0usize;
    let mut open_clips = 0usize;

    for cmd in &scene.commands {
        match cmd {
            DrawCommand::PushClip(_) => {
                let _ = write!(out, r#"<g clip-path="url(#draki-clip-{clip_id})">"#);
                clip_id += 1;
                open_clips += 1;
            }
            DrawCommand::PopClip => {
                if open_clips > 0 {
                    out.push_str("</g>");
                    open_clips -= 1;
                }
            }
            DrawCommand::FillPath { commands, color } => {
                out.push_str(r#"<path d=""#);
                write_path_d(&mut out, commands);
                let _ = write!(out, r#"" fill="{}" stroke="none"/>"#, CssRgba(*color));
            }
            DrawCommand::StrokePath { commands, stroke } => {
                let cap = if stroke.round_cap { "round" } else { "butt" };
                let join = if stroke.round_join { "round" } else { "miter" };
                out.push_str(r#"<path d=""#);
                write_path_d(&mut out, commands);
                let _ = write!(
                    out,
                    r#"" fill="none" stroke="{}" stroke-width=""#,
                    CssRgba(stroke.color)
                );
                push_fixed2(&mut out, stroke.width);
                let _ = write!(out, r#"" stroke-linecap="{cap}" stroke-linejoin="{join}""#);
                if let Some([a, b]) = stroke.dash {
                    let _ = write!(
                        out,
                        r#" stroke-dasharray="{:.1} {:.1}""#,
                        svg_num(a),
                        svg_num(b)
                    );
                }
                out.push_str("/>");
            }
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                out.push_str(r#"<rect x=""#);
                push_fixed2(&mut out, rect.x);
                out.push_str(r#"" y=""#);
                push_fixed2(&mut out, rect.y);
                out.push_str(r#"" width=""#);
                push_fixed2(&mut out, rect.width);
                out.push_str(r#"" height=""#);
                push_fixed2(&mut out, rect.height);
                out.push_str(r#"" rx=""#);
                push_fixed2(&mut out, *radius);
                let _ = write!(out, r#"" fill="{}"/>"#, CssRgba(*color));
            }
            DrawCommand::StrokeRect {
                rect,
                stroke,
                radius,
            } => {
                out.push_str(r#"<rect x=""#);
                push_fixed2(&mut out, rect.x);
                out.push_str(r#"" y=""#);
                push_fixed2(&mut out, rect.y);
                out.push_str(r#"" width=""#);
                push_fixed2(&mut out, rect.width);
                out.push_str(r#"" height=""#);
                push_fixed2(&mut out, rect.height);
                out.push_str(r#"" rx=""#);
                push_fixed2(&mut out, *radius);
                let _ = write!(
                    out,
                    r#"" fill="none" stroke="{}" stroke-width=""#,
                    CssRgba(stroke.color)
                );
                push_fixed2(&mut out, stroke.width);
                out.push_str(r#""/>"#);
            }
            DrawCommand::FillCircle {
                center,
                radius,
                color,
            } => {
                out.push_str(r#"<circle cx=""#);
                push_fixed2(&mut out, center.x);
                out.push_str(r#"" cy=""#);
                push_fixed2(&mut out, center.y);
                out.push_str(r#"" r=""#);
                push_fixed2(&mut out, *radius);
                let _ = write!(out, r#"" fill="{}"/>"#, CssRgba(*color));
            }
            DrawCommand::StrokeCircle {
                center,
                radius,
                stroke,
            } => {
                out.push_str(r#"<circle cx=""#);
                push_fixed2(&mut out, center.x);
                out.push_str(r#"" cy=""#);
                push_fixed2(&mut out, center.y);
                out.push_str(r#"" r=""#);
                push_fixed2(&mut out, *radius);
                let _ = write!(
                    out,
                    r#"" fill="none" stroke="{}" stroke-width=""#,
                    CssRgba(stroke.color)
                );
                push_fixed2(&mut out, stroke.width);
                out.push_str(r#""/>"#);
            }
            DrawCommand::Line { from, to, stroke } => {
                out.push_str(r#"<line x1=""#);
                push_fixed2(&mut out, from.x);
                out.push_str(r#"" y1=""#);
                push_fixed2(&mut out, from.y);
                out.push_str(r#"" x2=""#);
                push_fixed2(&mut out, to.x);
                out.push_str(r#"" y2=""#);
                push_fixed2(&mut out, to.y);
                let _ = write!(
                    out,
                    r#"" stroke="{}" stroke-width=""#,
                    CssRgba(stroke.color)
                );
                push_fixed2(&mut out, stroke.width);
                out.push('"');
                if let Some([a, b]) = stroke.dash {
                    let _ = write!(
                        out,
                        r#" stroke-dasharray="{:.1} {:.1}""#,
                        svg_num(a),
                        svg_num(b)
                    );
                }
                out.push_str("/>");
            }
            DrawCommand::Text(t) => {
                let anchor = match t.align_x {
                    TextAlignH::Left => "start",
                    TextAlignH::Center => "middle",
                    TextAlignH::Right => "end",
                };
                let baseline = match t.align_y {
                    TextAlignV::Top => "hanging",
                    TextAlignV::Center => "central",
                    TextAlignV::Bottom => "text-after-edge",
                };
                let weight = if t.bold {
                    r#" font-weight="600""#
                } else {
                    ""
                };
                out.push_str(r#"<text x=""#);
                push_fixed2(&mut out, t.position.x);
                out.push_str(r#"" y=""#);
                push_fixed2(&mut out, t.position.y);
                let _ = write!(
                    out,
                    r#"" fill="{}" font-size="{:.1}" font-family="system-ui, sans-serif" text-anchor="{anchor}" dominant-baseline="{baseline}"{weight}>"#,
                    CssRgba(t.color),
                    svg_num(t.size)
                );
                write_escaped_xml(&mut out, &t.content);
                out.push_str("</text>");
            }
        }
    }

    while open_clips > 0 {
        out.push_str("</g>");
        open_clips -= 1;
    }

    out.push_str("</svg>");
    out
}

#[inline]
fn estimate_path_bytes(commands: &[PathCmd]) -> usize {
    let per_cmd = if matches!(commands.get(1), Some(PathCmd::CubicTo { .. })) {
        52
    } else {
        20
    };
    commands.len().saturating_mul(per_cmd)
}

fn write_path_d(out: &mut String, commands: &[PathCmd]) {
    for (i, cmd) in commands.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        match *cmd {
            PathCmd::MoveTo(p) => {
                out.push('M');
                push_fixed2(out, p.x);
                out.push(' ');
                push_fixed2(out, p.y);
            }
            PathCmd::LineTo(p) => {
                out.push('L');
                push_fixed2(out, p.x);
                out.push(' ');
                push_fixed2(out, p.y);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                out.push('C');
                push_fixed2(out, c1.x);
                out.push(' ');
                push_fixed2(out, c1.y);
                out.push(' ');
                push_fixed2(out, c2.x);
                out.push(' ');
                push_fixed2(out, c2.y);
                out.push(' ');
                push_fixed2(out, to.x);
                out.push(' ');
                push_fixed2(out, to.y);
            }
            PathCmd::Close => out.push('Z'),
        }
    }
}

fn write_escaped_xml(out: &mut String, s: &str) {
    let mut last = 0usize;
    for (i, b) in s.bytes().enumerate() {
        let esc = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => continue,
        };
        if last < i {
            out.push_str(&s[last..i]);
        }
        out.push_str(esc);
        last = i + 1;
    }
    if last < s.len() {
        out.push_str(&s[last..]);
    }
}

#[inline]
fn push_fixed2(out: &mut String, v: f32) {
    let v = svg_num(v);
    if v.abs() < 1_000_000.0 {
        let scaled = (f64::from(v) * 100.0).round() as i64;
        if scaled < 0 {
            out.push('-');
        }
        let abs = scaled.unsigned_abs();
        push_u64(out, abs / 100);
        let frac = (abs % 100) as u8;
        out.push('.');
        out.push((b'0' + frac / 10) as char);
        out.push((b'0' + frac % 10) as char);
    } else {
        let _ = write!(out, "{v:.2}");
    }
}

#[inline]
fn push_u64(out: &mut String, mut n: u64) {
    if n < 10 {
        out.push((b'0' + n as u8) as char);
        return;
    }
    let mut buf = [0u8; 20];
    let mut idx = buf.len();
    while n > 0 {
        idx -= 1;
        buf[idx] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    if let Ok(s) = std::str::from_utf8(&buf[idx..]) {
        out.push_str(s);
    }
}

#[inline]
fn svg_num(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn finite_unit(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { fallback }
}
