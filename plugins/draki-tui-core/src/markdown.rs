//! Lightweight Markdown parser rendering styled Ratatui lines.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::renderer::sanitize_terminal_text;

/// Converts Markdown source text into styled Ratatui lines for terminal display.
pub fn markdown_to_lines(source: &str, base_style: Style) -> Vec<Line<'static>> {
    let clean_source = sanitize_terminal_text(source, true);
    let mut lines = Vec::new();
    let mut in_code_block = false;

    for raw in clean_source.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            if in_code_block {
                let lang = trimmed.trim_start_matches('`').trim();
                if !lang.is_empty() {
                    lines.push(Line::from(Span::styled(
                        format!("┌─ {lang}"),
                        base_style.fg(Color::DarkGray),
                    )));
                }
            }
            continue;
        }

        if in_code_block {
            lines.push(Line::from(Span::styled(
                format!("│ {raw}"),
                base_style.fg(Color::Cyan),
            )));
            continue;
        }

        if trimmed.is_empty() {
            lines.push(Line::from(""));
            continue;
        }

        if is_horizontal_rule(trimmed) {
            lines.push(Line::from(Span::styled(
                "────────────────────────",
                base_style.fg(Color::DarkGray),
            )));
            continue;
        }

        if let Some((level, heading)) = parse_heading(trimmed) {
            let color = match level {
                1 => Color::Cyan,
                2 => Color::Blue,
                _ => Color::Yellow,
            };
            lines.push(Line::from(Span::styled(
                heading.to_string(),
                base_style.fg(color).add_modifier(Modifier::BOLD),
            )));
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix('>') {
            lines.push(Line::from(vec![
                Span::styled("│ ", base_style.fg(Color::DarkGray)),
                Span::styled(
                    quote.trim().to_string(),
                    base_style.add_modifier(Modifier::ITALIC),
                ),
            ]));
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            lines.push(Line::from(vec![
                Span::styled("• ", base_style.fg(Color::Yellow)),
                Span::styled(item.trim().to_string(), base_style),
            ]));
            continue;
        }

        lines.push(Line::from(Span::styled(raw.to_string(), base_style)));
    }

    if lines.is_empty() {
        lines.push(Line::from(""));
    }
    lines
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

fn is_horizontal_rule(line: &str) -> bool {
    let stripped: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    stripped.len() >= 3
        && (stripped.bytes().all(|b| b == b'-')
            || stripped.bytes().all(|b| b == b'*')
            || stripped.bytes().all(|b| b == b'_'))
}
