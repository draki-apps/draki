//! Pure-Rust Markdown renderer producing semantic [`crate::WebNode`] trees.

use crate::node::{
    WebNode, WebTextSpan, column, divider, image, rich_text, text, web_anchor, web_html,
};
use crate::render::sanitize_url;
use crate::style::{WebColor, WebSpacing, WebStyle};

/// Parses Markdown source into a semantic column of [`WebNode`] elements.
pub fn parse_markdown<M: Clone + 'static>(source: &str) -> WebNode<M> {
    let mut blocks: Vec<WebNode<M>> = Vec::new();
    let mut in_code_block = false;
    let mut code_lines: Vec<String> = Vec::new();
    let mut code_lang = String::new();
    let mut paragraph_lines: Vec<&str> = Vec::new();
    let mut list_kind: Option<ListKind> = None;
    let mut list_items: Vec<WebNode<M>> = Vec::new();

    let flush_paragraph = |lines: &mut Vec<&str>, out: &mut Vec<WebNode<M>>| {
        if lines.is_empty() {
            return;
        }
        let joined = lines.join(" ");
        lines.clear();
        let spans = parse_inline_spans(&joined);
        out.push(rich_text(spans).style(WebStyle::new().line_height(1.6)));
    };

    let flush_list = |kind: &mut Option<ListKind>, items: &mut Vec<WebNode<M>>, out: &mut Vec<WebNode<M>>| {
        let Some(kind) = kind.take() else {
            return;
        };
        if items.is_empty() {
            return;
        }
        let tag = match kind {
            ListKind::Unordered => "ul",
            ListKind::Ordered => "ol",
        };
        let nodes = std::mem::take(items);
        out.push(
            web_html(tag, nodes).style(WebStyle::new().margin(WebSpacing::trbl(0.0, 0.0, 0.0, 0.0))),
        );
    };

    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            if in_code_block {
                let code = code_lines.join("\n");
                let mut node = web_html("pre", vec![web_html("code", vec![text(code)])]).style(
                    WebStyle::new()
                        .padding(WebSpacing::all(12.0))
                        .radius(8.0)
                        .bg(WebColor::rgba(15, 23, 42, 0.85))
                        .text_color(WebColor::rgb(226, 232, 240))
                        .font_family("ui-monospace, SFMono-Regular, Menlo, monospace")
                        .font_size(13.0),
                );
                if !code_lang.is_empty() {
                    node = node.data("lang", code_lang.clone());
                }
                blocks.push(node);
                code_lines.clear();
                code_lang.clear();
                in_code_block = false;
            } else {
                in_code_block = true;
                code_lang = rest.trim().to_string();
            }
            continue;
        }

        if in_code_block {
            code_lines.push(raw_line.to_string());
            continue;
        }

        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            continue;
        }

        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            blocks.push(divider());
            continue;
        }

        if let Some((level, heading_text)) = parse_heading(trimmed) {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            let tag = match level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            };
            let size = match level {
                1 => 28.0,
                2 => 22.0,
                3 => 18.0,
                _ => 15.0,
            };
            blocks.push(
                web_html(tag, vec![text(heading_text)]).style(
                    WebStyle::new()
                        .font_size(size)
                        .font_weight(700)
                        .line_height(1.3),
                ),
            );
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix("> ") {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            blocks.push(
                web_html("blockquote", vec![rich_text(parse_inline_spans(quote))]).style(
                    WebStyle::new()
                        .padding(WebSpacing::xy(12.0, 6.0))
                        .custom_prop("border-left", "3px solid rgba(148, 163, 184, 0.5)")
                        .opacity(0.85),
                ),
            );
            continue;
        }

        if let Some((kind, item)) = parse_list_item(trimmed) {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            if list_kind.is_some() && list_kind != Some(kind) {
                flush_list(&mut list_kind, &mut list_items, &mut blocks);
            }
            list_kind = Some(kind);
            list_items.push(
                web_html("li", vec![rich_text(parse_inline_spans(item))])
                    .style(WebStyle::new().margin(WebSpacing::trbl(0.0, 0.0, 0.0, 0.0))),
            );
            continue;
        }

        if let Some((alt, src)) = parse_standalone_image(trimmed) {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            if let Some(safe_src) = sanitize_url(src, true) {
                blocks.push(image(safe_src, alt));
            } else {
                blocks.push(text(alt));
            }
            continue;
        }

        if let Some((label, href)) = parse_standalone_link(trimmed) {
            flush_paragraph(&mut paragraph_lines, &mut blocks);
            flush_list(&mut list_kind, &mut list_items, &mut blocks);
            let safe_href = sanitize_url(href, false).unwrap_or_else(|| "#".to_string());
            blocks.push(web_anchor(safe_href, vec![text(label)]));
            continue;
        }

        flush_list(&mut list_kind, &mut list_items, &mut blocks);
        paragraph_lines.push(trimmed);
    }

    flush_paragraph(&mut paragraph_lines, &mut blocks);
    flush_list(&mut list_kind, &mut list_items, &mut blocks);
    if in_code_block && !code_lines.is_empty() {
        blocks.push(web_html(
            "pre",
            vec![web_html("code", vec![text(code_lines.join("\n"))])],
        ));
    }

    column(blocks)
        .class("draki-markdown")
        .data("widget", "markdown")
        .style(WebStyle::new().gap(8.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListKind {
    Unordered,
    Ordered,
}

fn parse_list_item(line: &str) -> Option<(ListKind, &str)> {
    if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return Some((ListKind::Unordered, item));
    }
    let bytes = line.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if (1..=6).contains(&idx)
        && bytes.get(idx) == Some(&b'.')
        && bytes.get(idx + 1) == Some(&b' ')
    {
        return Some((ListKind::Ordered, &line[idx + 2..]));
    }
    None
}

fn parse_heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    Some((hashes, rest.trim()))
}

fn parse_standalone_image(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("![")?;
    let (alt, tail) = rest.split_once("](")?;
    let src = tail.strip_suffix(')')?;
    if src.is_empty() {
        return None;
    }
    Some((alt, src))
}

fn parse_standalone_link(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('[')?;
    let (label, tail) = rest.split_once("](")?;
    let href = tail.strip_suffix(')')?;
    if label.is_empty() || href.is_empty() {
        return None;
    }
    Some((label, href))
}

fn parse_inline_spans(input: &str) -> Vec<WebTextSpan> {
    let mut spans = Vec::new();
    let mut rest = input;

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            spans.push(WebTextSpan::new(&after[..end]).bold());
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            spans.push(WebTextSpan::new(&after[..end]).code());
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('*')
            && let Some(end) = after.find('*')
        {
            spans.push(WebTextSpan::new(&after[..end]).italic());
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after_bang) = rest.strip_prefix("![")
            && let Some(mid) = after_bang.find("](")
            && let Some(close_rel) = after_bang[mid + 2..].find(')')
        {
            let alt = &after_bang[..mid];
            let src = &after_bang[mid + 2..mid + 2 + close_rel];
            if !src.is_empty() && !alt.contains('\n') && !src.contains('\n') {
                if let Some(safe_src) = sanitize_url(src, true) {
                    spans.push(WebTextSpan::new(alt).image_src(safe_src));
                } else if !alt.is_empty() {
                    spans.push(WebTextSpan::new(alt));
                }
                rest = &after_bang[mid + 2 + close_rel + 1..];
                continue;
            }
        }
        if let Some(after_open) = rest.strip_prefix('[')
            && let Some(mid) = after_open.find("](")
            && let Some(close_rel) = after_open[mid + 2..].find(')')
        {
            let label = &after_open[..mid];
            let href = &after_open[mid + 2..mid + 2 + close_rel];
            if !label.is_empty()
                && !href.is_empty()
                && !label.contains('\n')
                && !href.contains('\n')
            {
                let safe_href = sanitize_url(href, false).unwrap_or_else(|| "#".to_string());
                spans.push(WebTextSpan::new(label).href(safe_href));
                rest = &after_open[mid + 2 + close_rel + 1..];
                continue;
            }
        }
        let first_len = rest.chars().next().map_or(0, char::len_utf8);
        // Stop before `!` so `![alt](src)` is not split into plain `!` plus a link.
        let next_special = rest[first_len..]
            .find(['*', '`', '[', '!'])
            .map(|idx| idx + first_len)
            .unwrap_or(rest.len());
        push_plain_span(&mut spans, &rest[..next_special]);
        rest = &rest[next_special..];
    }

    if spans.is_empty() {
        spans.push(WebTextSpan::new(input));
    }
    spans
}

fn push_plain_span(spans: &mut Vec<WebTextSpan>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && !last.bold
        && !last.italic
        && !last.code
        && !last.underline
        && !last.strikethrough
        && last.color.is_none()
        && last.href.is_none()
        && last.image_src.is_none()
        && last.style.is_empty()
    {
        last.text.push_str(text);
        return;
    }
    spans.push(WebTextSpan::new(text));
}
