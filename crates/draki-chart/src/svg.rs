//! Engine-agnostic SVG serializer for [`ChartScene`] (headless testing & export).

use std::fmt::Write as _;

use crate::scene::{ChartScene, DrawCommand, PathCmd, TextAlignH, TextAlignV};

/// Serializes a rendered [`ChartScene`] display list into a standalone SVG 1.1 document.
pub fn scene_to_svg(scene: &ChartScene) -> String {
    let w = scene.size.width.max(1.0);
    let h = scene.size.height.max(1.0);
    let mut out = String::with_capacity(scene.commands.len() * 64 + 128);
    let mut defs = String::new();
    let mut body = String::new();
    let mut clip_id = 0usize;
    let mut open_clips = 0usize;

    for cmd in &scene.commands {
        match cmd {
            DrawCommand::PushClip(rect) => {
                let id = format!("draki-clip-{clip_id}");
                clip_id += 1;
                let _ = write!(
                    defs,
                    r#"<clipPath id="{id}"><rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}"/></clipPath>"#,
                    rect.x, rect.y, rect.width, rect.height
                );
                let _ = write!(body, r#"<g clip-path="url(#{id})">"#);
                open_clips += 1;
            }
            DrawCommand::PopClip => {
                if open_clips > 0 {
                    body.push_str("</g>");
                    open_clips -= 1;
                }
            }
            DrawCommand::FillPath { commands, color } => {
                let d = format_path_d(commands);
                let _ = write!(
                    body,
                    r#"<path d="{d}" fill="{}" stroke="none"/>"#,
                    color.to_css_rgba()
                );
            }
            DrawCommand::StrokePath { commands, stroke } => {
                let d = format_path_d(commands);
                let dash = stroke
                    .dash
                    .map(|[a, b]| format!(r#" stroke-dasharray="{a:.1} {b:.1}""#))
                    .unwrap_or_default();
                let cap = if stroke.round_cap { "round" } else { "butt" };
                let join = if stroke.round_join { "round" } else { "miter" };
                let _ = write!(
                    body,
                    r#"<path d="{d}" fill="none" stroke="{}" stroke-width="{:.2}" stroke-linecap="{cap}" stroke-linejoin="{join}"{dash}/>"#,
                    stroke.color.to_css_rgba(),
                    stroke.width
                );
            }
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                let _ = write!(
                    body,
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{:.2}" fill="{}"/>"#,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    radius,
                    color.to_css_rgba()
                );
            }
            DrawCommand::StrokeRect {
                rect,
                stroke,
                radius,
            } => {
                let _ = write!(
                    body,
                    r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{:.2}" fill="none" stroke="{}" stroke-width="{:.2}"/>"#,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    radius,
                    stroke.color.to_css_rgba(),
                    stroke.width
                );
            }
            DrawCommand::FillCircle {
                center,
                radius,
                color,
            } => {
                let _ = write!(
                    body,
                    r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="{}"/>"#,
                    center.x,
                    center.y,
                    radius,
                    color.to_css_rgba()
                );
            }
            DrawCommand::StrokeCircle {
                center,
                radius,
                stroke,
            } => {
                let _ = write!(
                    body,
                    r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="none" stroke="{}" stroke-width="{:.2}"/>"#,
                    center.x,
                    center.y,
                    radius,
                    stroke.color.to_css_rgba(),
                    stroke.width
                );
            }
            DrawCommand::Line { from, to, stroke } => {
                let dash = stroke
                    .dash
                    .map(|[a, b]| format!(r#" stroke-dasharray="{a:.1} {b:.1}""#))
                    .unwrap_or_default();
                let _ = write!(
                    body,
                    r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{}" stroke-width="{:.2}"{dash}/>"#,
                    from.x,
                    from.y,
                    to.x,
                    to.y,
                    stroke.color.to_css_rgba(),
                    stroke.width
                );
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
                let _ = write!(
                    body,
                    r#"<text x="{:.2}" y="{:.2}" fill="{}" font-size="{:.1}" font-family="system-ui, sans-serif" text-anchor="{anchor}" dominant-baseline="{baseline}"{weight}>{}</text>"#,
                    t.position.x,
                    t.position.y,
                    t.color.to_css_rgba(),
                    t.size,
                    escape_xml(&t.content)
                );
            }
        }
    }

    while open_clips > 0 {
        body.push_str("</g>");
        open_clips -= 1;
    }

    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.1} {h:.1}" width="{w:.1}" height="{h:.1}">"#
    );
    if !defs.is_empty() {
        let _ = write!(out, "<defs>{defs}</defs>");
    }
    out.push_str(&body);
    out.push_str("</svg>");
    out
}

fn format_path_d(commands: &[PathCmd]) -> String {
    let mut d = String::with_capacity(commands.len() * 18);
    for cmd in commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                let _ = write!(d, "M{:.2} {:.2} ", p.x, p.y);
            }
            PathCmd::LineTo(p) => {
                let _ = write!(d, "L{:.2} {:.2} ", p.x, p.y);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let _ = write!(
                    d,
                    "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} ",
                    c1.x, c1.y, c2.x, c2.y, to.x, to.y
                );
            }
            PathCmd::Close => d.push_str("Z "),
        }
    }
    d.trim_end().to_string()
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
