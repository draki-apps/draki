//! Markdown rendering helpers backed by `gpui_component::text::TextView` and a lightweight block AST.

use gpui::{Div, ElementId, FontWeight, ParentElement, SharedString, Styled, div, px};
use gpui_component::text::{TextView, TextViewStyle};

use crate::color::rgba_f32;

/// Structured Markdown block representation useful for headless tests and custom Typora renderers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading { level: u8, text: String },
    CodeBlock { lang: Option<String>, code: String },
    Blockquote(String),
    BulletItem(String),
    OrderedItem { number: usize, text: String },
    Divider,
    Paragraph(String),
}

/// Renders Markdown using `gpui_component::text::TextView::markdown` with mouse selection enabled.
pub fn render_markdown(id: impl Into<ElementId>, source: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, source).selectable(true)
}

const DEFAULT_MARKDOWN_FONT_SIZE: f32 = 14.0;

fn resolve_markdown_font_size(font_size: f32) -> f32 {
    if font_size.is_finite() && font_size > 0.0 {
        font_size
    } else {
        DEFAULT_MARKDOWN_FONT_SIZE
    }
}

/// Renders Markdown using `gpui_component::text::TextView::markdown` with mouse selection enabled
/// and an explicit base font size (scaling body text and headings together).
///
/// The returned [`TextView`] supports chaining `.selectable(...)`, `.on_link_click(...)`,
/// `.style(...)`, and standard [`gpui::Styled`] modifiers.
pub fn render_markdown_with_size(
    id: impl Into<ElementId>,
    source: impl Into<SharedString>,
    font_size: f32,
) -> TextView {
    let clamped = resolve_markdown_font_size(font_size);
    let style = TextViewStyle {
        heading_base_font_size: px(clamped),
        ..Default::default()
    };
    TextView::markdown(id, source)
        .selectable(true)
        .text_size(px(clamped))
        .style(style)
}

/// Parses a Markdown document into structured [`MarkdownBlock`] items.
pub fn parse_markdown_blocks(source: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut lines = source.lines().peekable();
    let mut paragraph_buf: Vec<&str> = Vec::new();

    let flush_paragraph = |buf: &mut Vec<&str>, out: &mut Vec<MarkdownBlock>| {
        if !buf.is_empty() {
            out.push(MarkdownBlock::Paragraph(buf.join(" ")));
            buf.clear();
        }
    };

    while let Some(raw_line) = lines.next() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("```") {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            let lang = rest.trim();
            let lang = if lang.is_empty() {
                None
            } else {
                Some(lang.to_string())
            };
            let mut code_lines = Vec::new();
            for next_line in lines.by_ref() {
                if next_line.trim().starts_with("```") {
                    break;
                }
                code_lines.push(next_line);
            }
            blocks.push(MarkdownBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        if is_horizontal_rule(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Divider);
            continue;
        }

        if let Some((level, text)) = parse_heading(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Heading {
                level,
                text: text.to_string(),
            });
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix('>') {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::Blockquote(quote.trim().to_string()));
            continue;
        }

        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::BulletItem(item.trim().to_string()));
            continue;
        }

        if let Some((number, text)) = parse_ordered_item(trimmed) {
            flush_paragraph(&mut paragraph_buf, &mut blocks);
            blocks.push(MarkdownBlock::OrderedItem {
                number,
                text: text.to_string(),
            });
            continue;
        }

        paragraph_buf.push(trimmed);
    }

    flush_paragraph(&mut paragraph_buf, &mut blocks);
    blocks
}

/// Renders pre-parsed [`MarkdownBlock`] items into a clean, Typora-inspired GPUI column.
pub fn render_markdown_blocks(blocks: &[MarkdownBlock], is_dark: bool, base_font_size: f32) -> Div {
    let fg = if is_dark {
        rgba_f32(236, 238, 242, 1.0)
    } else {
        rgba_f32(24, 24, 27, 1.0)
    };
    let muted = if is_dark {
        rgba_f32(161, 161, 170, 1.0)
    } else {
        rgba_f32(113, 113, 122, 1.0)
    };
    let code_bg = if is_dark {
        rgba_f32(255, 255, 255, 0.06)
    } else {
        rgba_f32(24, 24, 27, 0.05)
    };
    let border = if is_dark {
        rgba_f32(255, 255, 255, 0.12)
    } else {
        rgba_f32(24, 24, 27, 0.12)
    };

    let mut root = div()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .w_full()
        .text_color(fg);
    for block in blocks {
        let el = match block {
            MarkdownBlock::Heading { level, text } => {
                let scale = match level {
                    1 => 1.75,
                    2 => 1.4,
                    3 => 1.18,
                    _ => 1.05,
                };
                div()
                    .text_size(px(base_font_size * scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pt(px(if *level <= 2 { 8.0 } else { 4.0 }))
                    .child(text.clone())
            }
            MarkdownBlock::CodeBlock { lang, code } => {
                let mut box_div = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(12.0))
                    .rounded(px(8.0))
                    .bg(code_bg)
                    .border(px(1.0))
                    .border_color(border);
                if let Some(lang_name) = lang {
                    box_div = box_div.child(
                        div()
                            .text_size(px((base_font_size - 3.0).max(10.0)))
                            .text_color(muted)
                            .child(lang_name.clone()),
                    );
                }
                box_div.child(
                    div()
                        .text_size(px((base_font_size - 1.5).max(11.0)))
                        .child(code.clone()),
                )
            }
            MarkdownBlock::Blockquote(text) => div()
                .pl(px(12.0))
                .py(px(4.0))
                .border_l(px(3.0))
                .border_color(border)
                .text_color(muted)
                .italic()
                .text_size(px(base_font_size))
                .child(text.clone()),
            MarkdownBlock::BulletItem(text) => div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .pl(px(6.0))
                .text_size(px(base_font_size))
                .child(div().text_color(muted).child("•"))
                .child(div().flex_1().child(text.clone())),
            MarkdownBlock::OrderedItem { number, text } => div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .pl(px(6.0))
                .text_size(px(base_font_size))
                .child(div().text_color(muted).child(format!("{number}.")))
                .child(div().flex_1().child(text.clone())),
            MarkdownBlock::Divider => div().w_full().h(px(1.0)).my(px(4.0)).bg(border),
            MarkdownBlock::Paragraph(text) => div()
                .text_size(px(base_font_size))
                .line_height(px(base_font_size * 1.6))
                .child(text.clone()),
        };
        root = root.child(el);
    }
    root
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

fn parse_ordered_item(line: &str) -> Option<(usize, &str)> {
    let dot_idx = line.find(". ")?;
    let number: usize = line[..dot_idx].parse().ok()?;
    Some((number, line[dot_idx + 2..].trim()))
}

fn is_horizontal_rule(line: &str) -> bool {
    let mut marker = None;
    let mut count = 0usize;
    for ch in line.chars() {
        if ch.is_whitespace() {
            continue;
        }
        match marker {
            None if matches!(ch, '-' | '*' | '_') => {
                marker = Some(ch);
                count = 1;
            }
            Some(m) if ch == m => {
                count += 1;
            }
            _ => return false,
        }
    }
    count >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_code_quotes_lists_dividers_and_paragraphs() {
        let md = "\
# Welcome to Draki

A Typora-style GPUI document
spanning two lines.

## Highlights

- Instant native rendering
- Liquid Glass chrome

1. First step
2. Second step

> Focus on writing.

```rust
fn main() {}
```

---
";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(
            blocks,
            vec![
                MarkdownBlock::Heading {
                    level: 1,
                    text: "Welcome to Draki".to_string(),
                },
                MarkdownBlock::Paragraph(
                    "A Typora-style GPUI document spanning two lines.".to_string()
                ),
                MarkdownBlock::Heading {
                    level: 2,
                    text: "Highlights".to_string(),
                },
                MarkdownBlock::BulletItem("Instant native rendering".to_string()),
                MarkdownBlock::BulletItem("Liquid Glass chrome".to_string()),
                MarkdownBlock::OrderedItem {
                    number: 1,
                    text: "First step".to_string(),
                },
                MarkdownBlock::OrderedItem {
                    number: 2,
                    text: "Second step".to_string(),
                },
                MarkdownBlock::Blockquote("Focus on writing.".to_string()),
                MarkdownBlock::CodeBlock {
                    lang: Some("rust".to_string()),
                    code: "fn main() {}".to_string(),
                },
                MarkdownBlock::Divider,
            ]
        );
    }

    #[test]
    fn empty_markdown_produces_no_blocks() {
        assert!(parse_markdown_blocks("   \n\n\t").is_empty());
    }

    #[test]
    fn handles_adjacent_blocks_heading_and_hr_boundaries_and_fenced_code_edges() {
        let md = "\
Intro paragraph
###### H6 OK
####### H7 Is Paragraph
#NoSpace
* Star bullet
+ Plus bullet
***
___
- - -
--
not. ordered
1.nospace
```
# not a heading

line two
```
Trailing paragraph
```rust
unclosed();";

        assert_eq!(
            parse_markdown_blocks(md),
            vec![
                MarkdownBlock::Paragraph("Intro paragraph".to_string()),
                MarkdownBlock::Heading {
                    level: 6,
                    text: "H6 OK".to_string(),
                },
                MarkdownBlock::Paragraph("####### H7 Is Paragraph #NoSpace".to_string()),
                MarkdownBlock::BulletItem("Star bullet".to_string()),
                MarkdownBlock::BulletItem("Plus bullet".to_string()),
                MarkdownBlock::Divider,
                MarkdownBlock::Divider,
                MarkdownBlock::Divider,
                MarkdownBlock::Paragraph("-- not. ordered 1.nospace".to_string()),
                MarkdownBlock::CodeBlock {
                    lang: None,
                    code: "# not a heading\n\nline two".to_string(),
                },
                MarkdownBlock::Paragraph("Trailing paragraph".to_string()),
                MarkdownBlock::CodeBlock {
                    lang: Some("rust".to_string()),
                    code: "unclosed();".to_string(),
                },
            ]
        );
    }

    #[test]
    fn markdown_font_size_guards_invalid_values() {
        assert_eq!(resolve_markdown_font_size(16.0), 16.0);
        assert_eq!(resolve_markdown_font_size(0.5), 0.5);
        for bad in [0.0, -0.0, -12.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(resolve_markdown_font_size(bad), DEFAULT_MARKDOWN_FONT_SIZE);
        }
    }
}
