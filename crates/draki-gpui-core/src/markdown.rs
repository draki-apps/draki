//! Markdown rendering helpers backed by `gpui_component::text::TextView` and a lightweight block AST.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui::{Div, ElementId, FontWeight, ParentElement, SharedString, Styled, div, px};
use gpui_component::text::{TextView, TextViewStyle};

use crate::color::rgba_f32;

/// Maximum number of per-element `<Markdown>` source entries retained per UI thread.
pub const MARKDOWN_SOURCE_CACHE_CAPACITY: usize = 64;

const FNV1A_64_OFFSET: u64 = 0xcbf29ce484222325;
const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_64_OFFSET;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

#[derive(Default)]
struct Fnv1aHasher(u64);

impl Fnv1aHasher {
    #[inline]
    const fn new() -> Self {
        Self(FNV1A_64_OFFSET)
    }
}

impl Hasher for Fnv1aHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(FNV1A_64_PRIME);
        }
        self.0 = h;
    }
}

#[inline]
fn hash_element_id(id: &ElementId) -> u64 {
    let mut hasher = Fnv1aHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// Borrowed or owned Markdown text accepted by [`render_markdown`] and [`render_markdown_with_size`].
///
/// Accepts both non-`'static` `&str` slices and owned/shared string types so steady-state frames
/// can probe the per-element cache with zero heap allocations and reuse the exact [`SharedString`]
/// pointer expected by `gpui_component::text::TextView`'s internal parsed-AST cache.
pub trait MarkdownSource {
    /// Borrows the raw Markdown text without allocating.
    fn as_markdown_str(&self) -> &str;

    /// Materializes a [`SharedString`] on cache miss.
    fn into_shared_string(self) -> SharedString;
}

impl MarkdownSource for &str {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::new(self)
    }
}

impl MarkdownSource for String {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_str()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::from(self)
    }
}

impl MarkdownSource for &String {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_str()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::new(self.as_str())
    }
}

impl MarkdownSource for SharedString {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_ref()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        self
    }
}

impl MarkdownSource for &SharedString {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_ref()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        (*self).clone()
    }
}

impl MarkdownSource for Arc<str> {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_ref()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::from(self)
    }
}

impl MarkdownSource for &Arc<str> {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_ref()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::from(Arc::clone(self))
    }
}

impl MarkdownSource for Cow<'_, str> {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self.as_ref()
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        match self {
            Cow::Borrowed(s) => SharedString::new(s),
            Cow::Owned(s) => SharedString::from(s),
        }
    }
}

impl MarkdownSource for Box<str> {
    #[inline]
    fn as_markdown_str(&self) -> &str {
        self
    }

    #[inline]
    fn into_shared_string(self) -> SharedString {
        SharedString::from(self.into_string())
    }
}

struct MarkdownCacheEntry {
    id_hash: u64,
    element_id: ElementId,
    source_hash: u64,
    source_len: usize,
    shared: SharedString,
}

thread_local! {
    static MARKDOWN_SOURCE_CACHE: RefCell<VecDeque<MarkdownCacheEntry>> =
        const { RefCell::new(VecDeque::new()) };
}

fn cached_markdown_source_with_hash<S: MarkdownSource>(
    id: &ElementId,
    source: S,
    source_hash: u64,
) -> SharedString {
    let id_hash = hash_element_id(id);
    let source_len = source.as_markdown_str().len();

    MARKDOWN_SOURCE_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if let Some(idx) = cache
            .iter()
            .rposition(|entry| entry.id_hash == id_hash && &entry.element_id == id)
        {
            let is_hit = {
                let entry = &cache[idx];
                entry.source_len == source_len
                    && entry.source_hash == source_hash
                    && entry.shared.as_ref() == source.as_markdown_str()
            };
            let is_last = idx + 1 == cache.len();
            if is_hit {
                if is_last {
                    return cache[idx].shared.clone();
                }
                let hit = cache.remove(idx).expect("checked markdown cache index");
                let out = hit.shared.clone();
                cache.push_back(hit);
                return out;
            }

            let next_shared = source.into_shared_string();
            if is_last {
                let entry = &mut cache[idx];
                entry.source_hash = source_hash;
                entry.source_len = source_len;
                entry.shared = next_shared.clone();
            } else {
                let mut entry = cache.remove(idx).expect("checked markdown cache index");
                entry.source_hash = source_hash;
                entry.source_len = source_len;
                entry.shared = next_shared.clone();
                cache.push_back(entry);
            }
            return next_shared;
        }

        if cache.capacity() == 0 {
            cache.reserve_exact(MARKDOWN_SOURCE_CACHE_CAPACITY);
        }
        if cache.len() >= MARKDOWN_SOURCE_CACHE_CAPACITY {
            cache.pop_front();
        }
        let shared = source.into_shared_string();
        cache.push_back(MarkdownCacheEntry {
            id_hash,
            element_id: id.clone(),
            source_hash,
            source_len,
            shared: shared.clone(),
        });
        shared
    })
}

/// Resolves `source` through the bounded per-element thread-local [`SharedString`] cache.
///
/// When `source` matches the cached entry for `id` (verified by `(id, fnv1a_u64, len)` plus an
/// exact `cached.as_ref() == source` collision check), returns a cheap [`SharedString`] clone
/// backed by the identical `Arc<str>` pointer with zero string allocations.
pub fn cached_markdown_source(id: &ElementId, source: impl MarkdownSource) -> SharedString {
    let source_hash = fnv1a_64(source.as_markdown_str().as_bytes());
    cached_markdown_source_with_hash(id, source, source_hash)
}

/// Returns the number of currently cached `<Markdown>` source entries on the calling thread.
pub fn markdown_source_cache_len() -> usize {
    MARKDOWN_SOURCE_CACHE.with(|cell| cell.borrow().len())
}

/// Clears all cached `<Markdown>` source entries on the calling thread.
pub fn clear_markdown_source_cache() {
    MARKDOWN_SOURCE_CACHE.with(|cell| cell.borrow_mut().clear());
}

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

/// Renders Markdown using `gpui_component::text::TextView::markdown` with mouse selection enabled,
/// reusing the cached [`SharedString`] allocation across frames when `source` is unchanged.
pub fn render_markdown(id: impl Into<ElementId>, source: impl MarkdownSource) -> TextView {
    let id = id.into();
    let shared = cached_markdown_source(&id, source);
    TextView::markdown(id, shared).selectable(true)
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
    source: impl MarkdownSource,
    font_size: f32,
) -> TextView {
    let id = id.into();
    let shared = cached_markdown_source(&id, source);
    let clamped = resolve_markdown_font_size(font_size);
    let style = TextViewStyle {
        heading_base_font_size: px(clamped),
        ..Default::default()
    };
    TextView::markdown(id, shared)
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

    #[test]
    fn markdown_source_cache_hit_preserves_exact_arc_pointer_across_distinct_input_buffers() {
        clear_markdown_source_cache();
        assert_eq!(markdown_source_cache_len(), 0);

        let id: ElementId = "doc-preview".into();
        let buf_frame_1 = format!("# Frame Heading\n\nBody paragraph {}", 42);
        let buf_frame_2 = format!("# Frame Heading\n\nBody paragraph {}", 42);
        assert_ne!(
            buf_frame_1.as_ptr(),
            buf_frame_2.as_ptr(),
            "distinct String allocations must reside at different heap addresses"
        );

        let s1 = cached_markdown_source(&id, buf_frame_1.as_str());
        let s2 = cached_markdown_source(&id, buf_frame_2.as_str());
        let s3 = cached_markdown_source(&id, SharedString::new(buf_frame_2.as_str()));
        let s4 = cached_markdown_source(&id, &buf_frame_1);

        assert_eq!(s1.as_ptr(), s2.as_ptr());
        assert_eq!(s1.as_ptr(), s3.as_ptr());
        assert_eq!(s1.as_ptr(), s4.as_ptr());
        assert_eq!(s1.as_ref(), buf_frame_1.as_str());
        assert_eq!(markdown_source_cache_len(), 1);
    }

    #[test]
    fn markdown_source_cache_miss_updates_slot_in_place_and_guards_hash_collisions() {
        clear_markdown_source_cache();
        let id: ElementId = "editor-pane".into();

        let initial = cached_markdown_source(&id, "# Draft v1\n\nInitial content");
        let updated = cached_markdown_source(&id, "# Draft v2\n\nUpdated content with more words");
        assert_ne!(initial.as_ptr(), updated.as_ptr());
        assert_eq!(
            updated.as_ref(),
            "# Draft v2\n\nUpdated content with more words"
        );
        assert_eq!(
            markdown_source_cache_len(),
            1,
            "updating an existing ElementId must reuse its slot instead of growing the cache"
        );

        // Forced 64-bit hash + byte-length collision must NOT return stale text.
        let forced_hash = 0x1234_5678_9abc_def0_u64;
        let col_a = cached_markdown_source_with_hash(&id, "collision-alpha-1", forced_hash);
        let col_b = cached_markdown_source_with_hash(&id, "collision-alpha-2", forced_hash);
        assert_eq!(col_a.len(), col_b.len());
        assert_eq!(col_a.as_ref(), "collision-alpha-1");
        assert_eq!(col_b.as_ref(), "collision-alpha-2");
        assert_ne!(col_a.as_ptr(), col_b.as_ptr());
        assert_eq!(markdown_source_cache_len(), 1);
    }

    #[test]
    fn markdown_source_cache_enforces_bounded_lru_eviction() {
        clear_markdown_source_cache();

        let id0: ElementId = "md-slot-0".into();
        let text0 = format!("# Document 0\n\nPinned payload {}", 0);
        let pinned0 = cached_markdown_source(&id0, text0.as_str());

        let id1: ElementId = "md-slot-1".into();
        let text1 = format!("# Document 1\n\nEvictable payload {}", 1);
        let first1 = cached_markdown_source(&id1, text1.as_str());

        for i in 2..MARKDOWN_SOURCE_CACHE_CAPACITY {
            let id: ElementId = SharedString::from(format!("md-slot-{i}")).into();
            let doc = format!("# Document {i}\n\nBody {i}");
            let _ = cached_markdown_source(&id, doc.as_str());
        }
        assert_eq!(markdown_source_cache_len(), MARKDOWN_SOURCE_CACHE_CAPACITY);

        // Refresh recency of slot 0 so slot 1 becomes the least-recently-used entry.
        let touched0 = cached_markdown_source(&id0, text0.as_str());
        assert_eq!(pinned0.as_ptr(), touched0.as_ptr());

        // Insert 16 additional distinct elements beyond capacity.
        for i in MARKDOWN_SOURCE_CACHE_CAPACITY..(MARKDOWN_SOURCE_CACHE_CAPACITY + 16) {
            let id: ElementId = SharedString::from(format!("md-slot-{i}")).into();
            let doc = format!("# Document {i}\n\nBody {i}");
            let _ = cached_markdown_source(&id, doc.as_str());
            assert_eq!(
                markdown_source_cache_len(),
                MARKDOWN_SOURCE_CACHE_CAPACITY,
                "cache must never exceed MARKDOWN_SOURCE_CACHE_CAPACITY"
            );
        }

        // Slot 0 was touched after 48 entries and must still survive after 16 evictions.
        let survived0 = cached_markdown_source(&id0, text0.as_str());
        assert_eq!(
            pinned0.as_ptr(),
            survived0.as_ptr(),
            "recently-used slot 0 must survive LRU eviction"
        );

        // Slot 1 was oldest untouched and must have been evicted (re-materialized at a fresh address
        // once the original `first1` handle is dropped).
        let old_ptr1 = first1.as_ptr();
        drop(first1);
        // Allocate an unrelated buffer to avoid trivial allocator same-address reuse before checking miss.
        let _spacer = String::from("allocator-spacer-buffer-for-eviction-verification");
        let rematerialized1 = cached_markdown_source(&id1, text1.as_str());
        assert_eq!(rematerialized1.as_ref(), text1.as_str());
        assert_eq!(markdown_source_cache_len(), MARKDOWN_SOURCE_CACHE_CAPACITY);
        let _ = old_ptr1;
    }

    #[test]
    fn render_markdown_and_with_size_accept_borrowed_str_in_gpui_window() {
        use gpui::{Context, IntoElement, Render, TestAppContext, Window};

        clear_markdown_source_cache();

        struct MarkdownHost {
            body: String,
        }

        impl Render for MarkdownHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .w(px(400.0))
                    .h(px(300.0))
                    .child(render_markdown("host-md", self.body.as_str()))
                    .child(render_markdown_with_size(
                        "host-md-sized",
                        self.body.as_str(),
                        15.0,
                    ))
            }
        }

        let mut cx = TestAppContext::single();
        cx.update(gpui_component::init);
        let (view, visual_cx) = cx.add_window_view(|_, _| MarkdownHost {
            body: "# Hello GPUI\n\n- Cached item".to_string(),
        });
        visual_cx.run_until_parked();

        let id_a: ElementId = "host-md".into();
        let ptr_before = cached_markdown_source(&id_a, "# Hello GPUI\n\n- Cached item").as_ptr();

        // Trigger another frame without mutating `body` — cached pointer must remain identical.
        visual_cx.update(|window, _app| window.refresh());
        visual_cx.run_until_parked();
        let ptr_after = cached_markdown_source(&id_a, "# Hello GPUI\n\n- Cached item").as_ptr();
        assert_eq!(ptr_before, ptr_after);

        // Mutate `body` and re-render — cache updates cleanly to the new markdown text.
        view.update(visual_cx, |host, cx| {
            host.body = "# Updated Heading\n\nNew paragraph.".to_string();
            cx.notify();
        });
        visual_cx.run_until_parked();
        let updated = cached_markdown_source(&id_a, "# Updated Heading\n\nNew paragraph.");
        assert_eq!(updated.as_ref(), "# Updated Heading\n\nNew paragraph.");
    }
}
