//! Lightweight, zero-dependency, UTF-8-safe syntax tokenizer for `<TextEditor language={...}>`.
//!
//! Produces structured [`SyntaxToken`] slices and XSS-safe [`crate::vdom::VNode`] `<span>` trees
//! whose text always lives inside `VNode::Text` nodes (never raw HTML).

use std::collections::BTreeMap;

use crate::vdom::{VElement, VHandlerFlags, VNamespace, VNode};

/// Scoped CSS variables and default dark/light token colors for syntax-highlighted `<TextEditor>`s.
pub const SYNTAX_HIGHLIGHT_CSS: &str = "\
:root, [data-theme=\"dark\"] { \
  --draki-editor-caret: #f4f4f5; \
  --draki-tok-keyword: #c084fc; \
  --draki-tok-string: #86efac; \
  --draki-tok-comment: #64748b; \
  --draki-tok-number: #fbbf24; \
  --draki-tok-type: #38bdf8; \
  --draki-tok-fn: #60a5fa; \
  --draki-tok-attr: #f472b6; \
  --draki-tok-punct: #94a3b8; \
}\n\
[data-theme=\"light\"] { \
  --draki-editor-caret: #09090b; \
  --draki-tok-keyword: #7c3aed; \
  --draki-tok-string: #15803d; \
  --draki-tok-comment: #64748b; \
  --draki-tok-number: #b45309; \
  --draki-tok-type: #0369a1; \
  --draki-tok-fn: #1d4ed8; \
  --draki-tok-attr: #be185d; \
  --draki-tok-punct: #475569; \
}\n\
.draki-tok-keyword { color: var(--draki-tok-keyword, #c084fc); font-weight: 500; }\n\
.draki-tok-string { color: var(--draki-tok-string, #86efac); }\n\
.draki-tok-comment { color: var(--draki-tok-comment, #64748b); font-style: italic; }\n\
.draki-tok-number { color: var(--draki-tok-number, #fbbf24); }\n\
.draki-tok-type { color: var(--draki-tok-type, #38bdf8); }\n\
.draki-tok-fn { color: var(--draki-tok-fn, #60a5fa); }\n\
.draki-tok-attr { color: var(--draki-tok-attr, #f472b6); }\n\
.draki-tok-punct { color: var(--draki-tok-punct, #94a3b8); }";

/// Semantic syntax highlight category mapped to `.draki-tok-*` CSS classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxTokenKind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    Type,
    Function,
    Attr,
    Punct,
}

impl SyntaxTokenKind {
    /// Returns the CSS class name for this token kind, or `None` for plain unstyled text.
    pub const fn css_class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Keyword => Some("draki-tok-keyword"),
            Self::String => Some("draki-tok-string"),
            Self::Comment => Some("draki-tok-comment"),
            Self::Number => Some("draki-tok-number"),
            Self::Type => Some("draki-tok-type"),
            Self::Function => Some("draki-tok-fn"),
            Self::Attr => Some("draki-tok-attr"),
            Self::Punct => Some("draki-tok-punct"),
        }
    }
}

/// Single lossless source slice produced by [`tokenize_code`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxToken {
    pub kind: SyntaxTokenKind,
    pub text: String,
}

/// Normalizes a user-supplied language alias to its canonical tokenizer identifier.
pub fn normalize_language(language: &str) -> &'static str {
    match language.trim().to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rust",
        "typescript" | "tsx" | "ts" => "typescript",
        "javascript" | "jsx" | "js" => "javascript",
        "markdown" | "md" => "markdown",
        "json" | "jsonc" => "json",
        "css" => "css",
        "html" | "htm" | "xml" => "html",
        _ => "plain",
    }
}

/// Tokenizes `source` for `language` into a lossless sequence of [`SyntaxToken`]s.
///
/// Concatenating `tok.text` across the returned vector always reproduces `source` identically.
pub fn tokenize_code(source: &str, language: &str) -> Vec<SyntaxToken> {
    if source.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    match normalize_language(language) {
        "rust" => tokenize_rust(source, &mut out),
        "typescript" | "javascript" => tokenize_js_ts(source, &mut out),
        "json" => tokenize_json(source, &mut out),
        "css" => tokenize_css(source, &mut out),
        "html" => tokenize_html(source, &mut out),
        "markdown" => tokenize_markdown(source, &mut out),
        _ => push_token(&mut out, SyntaxTokenKind::Plain, source),
    }
    out
}

/// Tokenizes `source` into XSS-safe [`VNode`] elements (`<span class="draki-tok-*">...</span>`
/// and `VNode::Text` nodes).
pub fn tokenize_to_vnodes(source: &str, language: &str) -> Vec<VNode> {
    tokenize_code(source, language)
        .into_iter()
        .map(|tok| match tok.kind.css_class() {
            Some(class_name) => {
                let mut attrs = BTreeMap::new();
                attrs.insert("class".to_string(), class_name.to_string());
                VNode::Element(VElement {
                    tag: "span".to_string(),
                    ns: VNamespace::Html,
                    draki_id: None,
                    key: None,
                    attrs,
                    input_value: None,
                    input_checked: None,
                    is_void: false,
                    raw_html: None,
                    handlers: VHandlerFlags::default(),
                    children: vec![VNode::Text(tok.text)],
                })
            }
            None => VNode::Text(tok.text),
        })
        .collect()
}

fn push_token(out: &mut Vec<SyntaxToken>, kind: SyntaxTokenKind, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut()
        && last.kind == kind
    {
        last.text.push_str(text);
        return;
    }
    out.push(SyntaxToken {
        kind,
        text: text.to_string(),
    });
}

fn next_char_len(s: &str, pos: usize) -> usize {
    s[pos..].chars().next().map_or(0, char::len_utf8)
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_quoted(src: &str, start: usize, quote: u8, multiline: bool) -> usize {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = start + 1;
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i += 1;
            if i < len {
                i += next_char_len(src, i);
            }
            continue;
        }
        if b == quote {
            return i + 1;
        }
        if !multiline && b == b'\n' {
            return i;
        }
        i += next_char_len(src, i);
    }
    len
}

fn scan_line_comment(src: &str, start: usize) -> usize {
    match src[start..].find('\n') {
        Some(rel) => start + rel,
        None => src.len(),
    }
}

fn scan_block_comment(src: &str, start: usize, nested: bool) -> usize {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = start + 2;
    let mut depth = 1usize;
    while i + 1 < len {
        if nested && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            depth += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
            continue;
        }
        i += next_char_len(src, i);
    }
    len
}

fn scan_number(src: &str, start: usize) -> usize {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = start;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    if bytes.get(i) == Some(&b'0')
        && let Some(&prefix) = bytes.get(i + 1)
        && matches!(prefix, b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
    {
        i += 2;
        while i < len && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
    } else {
        while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
            i += 1;
        }
        if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
            i += 1;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                i += 1;
            }
        }
        if bytes.get(i).is_some_and(|b| matches!(b, b'e' | b'E')) {
            let mut exp = i + 1;
            if bytes.get(exp).is_some_and(|b| matches!(b, b'+' | b'-')) {
                exp += 1;
            }
            if bytes.get(exp).is_some_and(u8::is_ascii_digit) {
                i = exp;
                while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                }
            }
        }
    }
    // Consume optional Rust/JS numeric suffix (`u32`, `f64`, `usize`, `n`).
    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    i
}

fn scan_rust_raw_string(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = start;
    if bytes.get(i) == Some(&b'b') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'r') {
        return None;
    }
    i += 1;
    let hash_start = i;
    while i < len && bytes[i] == b'#' {
        i += 1;
    }
    let hashes = i - hash_start;
    if bytes.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    while i < len {
        if bytes[i] == b'"' {
            let mut matched = 0usize;
            while matched < hashes && bytes.get(i + 1 + matched) == Some(&b'#') {
                matched += 1;
            }
            if matched == hashes {
                return Some(i + 1 + hashes);
            }
        }
        i += next_char_len(src, i);
    }
    Some(len)
}

fn scan_rust_attribute(src: &str, start: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    if bytes.get(start) != Some(&b'#') {
        return None;
    }
    let mut i = start + 1;
    if bytes.get(i) == Some(&b'!') {
        i += 1;
    }
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    while i < len {
        match bytes[i] {
            b'"' => i = scan_quoted(src, i, b'"', true),
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += next_char_len(src, i),
        }
    }
    Some(len)
}

fn is_rust_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    )
}

fn is_rust_primitive_type(ident: &str) -> bool {
    matches!(
        ident,
        "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
            | "String"
            | "Vec"
            | "Option"
            | "Result"
            | "Box"
            | "Rc"
            | "Arc"
            | "BTreeMap"
            | "HashMap"
            | "HashSet"
    )
}

fn is_pascal_case(ident: &str) -> bool {
    let mut chars = ident.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.any(|c| c.is_ascii_lowercase())
}

fn tokenize_rust(src: &str, out: &mut Vec<SyntaxToken>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Plain, &src[start..i]);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = scan_line_comment(src, i);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = scan_block_comment(src, i, true);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'#'
            && let Some(end) = scan_rust_attribute(src, i)
        {
            push_token(out, SyntaxTokenKind::Attr, &src[i..end]);
            i = end;
            continue;
        }
        if matches!(b, b'r' | b'b')
            && let Some(end) = scan_rust_raw_string(src, i)
        {
            push_token(out, SyntaxTokenKind::String, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'"' {
            let end = scan_quoted(src, i, b'"', true);
            push_token(out, SyntaxTokenKind::String, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'\'' {
            // Distinguish lifetime `'a` / `'static` from char literal `'x'` / `'\n'`.
            if let Some(&next_b) = bytes.get(i + 1)
                && is_ident_start(next_b)
            {
                let mut end = i + 2;
                while end < len && is_ident_continue(bytes[end]) {
                    end += 1;
                }
                if bytes.get(end) == Some(&b'\'') && end == i + 2 {
                    push_token(out, SyntaxTokenKind::String, &src[i..end + 1]);
                    i = end + 1;
                } else {
                    push_token(out, SyntaxTokenKind::Attr, &src[i..end]);
                    i = end;
                }
                continue;
            }
            let end = scan_quoted(src, i, b'\'', false);
            push_token(out, SyntaxTokenKind::String, &src[i..end]);
            i = end;
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number(src, i);
            push_token(out, SyntaxTokenKind::Number, &src[i..end]);
            i = end;
            continue;
        }
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let ident = &src[start..i];
            if bytes.get(i) == Some(&b'!') && bytes.get(i + 1) != Some(&b'=') {
                // Macro invocation such as `println!` or `vec!`.
                i += 1;
                push_token(out, SyntaxTokenKind::Function, &src[start..i]);
                continue;
            }
            let kind = if is_rust_keyword(ident) {
                SyntaxTokenKind::Keyword
            } else if is_rust_primitive_type(ident) || is_pascal_case(ident) {
                SyntaxTokenKind::Type
            } else if bytes.get(i) == Some(&b'(') {
                SyntaxTokenKind::Function
            } else {
                SyntaxTokenKind::Plain
            };
            push_token(out, kind, ident);
            continue;
        }
        if b.is_ascii_punctuation() {
            push_token(out, SyntaxTokenKind::Punct, &src[i..i + 1]);
            i += 1;
            continue;
        }
        let step = next_char_len(src, i);
        push_token(out, SyntaxTokenKind::Plain, &src[i..i + step]);
        i += step;
    }
}

fn is_js_ts_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "abstract"
            | "as"
            | "async"
            | "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "declare"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "from"
            | "function"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "infer"
            | "instanceof"
            | "interface"
            | "keyof"
            | "let"
            | "namespace"
            | "new"
            | "null"
            | "of"
            | "private"
            | "protected"
            | "public"
            | "readonly"
            | "return"
            | "satisfies"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "undefined"
            | "var"
            | "void"
            | "while"
            | "yield"
    )
}

fn is_ts_builtin_type(ident: &str) -> bool {
    matches!(
        ident,
        "string"
            | "number"
            | "boolean"
            | "any"
            | "unknown"
            | "never"
            | "object"
            | "symbol"
            | "bigint"
            | "Promise"
            | "Array"
            | "Record"
            | "Map"
            | "Set"
            | "Partial"
            | "Readonly"
    )
}

fn tokenize_js_ts(src: &str, out: &mut Vec<SyntaxToken>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Plain, &src[start..i]);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = scan_line_comment(src, i);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = scan_block_comment(src, i, false);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if matches!(b, b'"' | b'\'' | b'`') {
            let end = scan_quoted(src, i, b, b == b'`');
            push_token(out, SyntaxTokenKind::String, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'@' && bytes.get(i + 1).is_some_and(|&c| is_ident_start(c)) {
            let start = i;
            i += 2;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Attr, &src[start..i]);
            continue;
        }
        if b.is_ascii_digit() {
            let end = scan_number(src, i);
            push_token(out, SyntaxTokenKind::Number, &src[i..end]);
            i = end;
            continue;
        }
        if is_ident_start(b) || b == b'$' {
            let start = i;
            i += 1;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'$') {
                i += 1;
            }
            let ident = &src[start..i];
            let kind = if is_js_ts_keyword(ident) {
                SyntaxTokenKind::Keyword
            } else if is_ts_builtin_type(ident) || is_pascal_case(ident) {
                SyntaxTokenKind::Type
            } else if bytes.get(i) == Some(&b'(') {
                SyntaxTokenKind::Function
            } else {
                SyntaxTokenKind::Plain
            };
            push_token(out, kind, ident);
            continue;
        }
        if b.is_ascii_punctuation() {
            push_token(out, SyntaxTokenKind::Punct, &src[i..i + 1]);
            i += 1;
            continue;
        }
        let step = next_char_len(src, i);
        push_token(out, SyntaxTokenKind::Plain, &src[i..i + step]);
        i += step;
    }
}

fn tokenize_json(src: &str, out: &mut Vec<SyntaxToken>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Plain, &src[start..i]);
            continue;
        }
        if b == b'"' {
            let end = scan_quoted(src, i, b'"', false);
            let mut look = end;
            while look < len && bytes[look].is_ascii_whitespace() {
                look += 1;
            }
            let kind = if bytes.get(look) == Some(&b':') {
                SyntaxTokenKind::Attr
            } else {
                SyntaxTokenKind::String
            };
            push_token(out, kind, &src[i..end]);
            i = end;
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let end = scan_number(src, i);
            push_token(out, SyntaxTokenKind::Number, &src[i..end]);
            i = end;
            continue;
        }
        if b.is_ascii_alphabetic() {
            let start = i;
            while i < len && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            let word = &src[start..i];
            let kind = if matches!(word, "true" | "false" | "null") {
                SyntaxTokenKind::Keyword
            } else {
                SyntaxTokenKind::Plain
            };
            push_token(out, kind, word);
            continue;
        }
        if matches!(b, b'{' | b'}' | b'[' | b']' | b':' | b',') {
            push_token(out, SyntaxTokenKind::Punct, &src[i..i + 1]);
            i += 1;
            continue;
        }
        let step = next_char_len(src, i);
        push_token(out, SyntaxTokenKind::Plain, &src[i..i + step]);
        i += step;
    }
}

fn tokenize_css(src: &str, out: &mut Vec<SyntaxToken>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut brace_depth = 0usize;

    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Plain, &src[start..i]);
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let end = scan_block_comment(src, i, false);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if matches!(b, b'"' | b'\'') {
            let end = scan_quoted(src, i, b, false);
            push_token(out, SyntaxTokenKind::String, &src[i..end]);
            i = end;
            continue;
        }
        if b == b'@' && bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            let start = i;
            i += 2;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Keyword, &src[start..i]);
            continue;
        }
        if b == b'#' {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_'))
            {
                i += 1;
            }
            let token = &src[start..i];
            let hex = &token[1..];
            let kind = if brace_depth > 0
                && matches!(hex.len(), 3 | 4 | 6 | 8)
                && hex.bytes().all(|c| c.is_ascii_hexdigit())
            {
                SyntaxTokenKind::Number
            } else {
                SyntaxTokenKind::Type
            };
            push_token(out, kind, token);
            continue;
        }
        if b == b'.' && brace_depth == 0 && bytes.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            let start = i;
            i += 2;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_'))
            {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Type, &src[start..i]);
            continue;
        }
        if b.is_ascii_digit() || (b == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let mut end = scan_number(src, i);
            if bytes.get(end) == Some(&b'%') {
                end += 1;
            }
            push_token(out, SyntaxTokenKind::Number, &src[i..end]);
            i = end;
            continue;
        }
        if b.is_ascii_alphabetic() || (b == b'-' && bytes.get(i + 1) == Some(&b'-')) {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_'))
            {
                i += 1;
            }
            let mut look = i;
            while look < len && bytes[look] == b' ' {
                look += 1;
            }
            let kind = if bytes.get(i) == Some(&b'(') {
                SyntaxTokenKind::Function
            } else if brace_depth > 0 && bytes.get(look) == Some(&b':') {
                SyntaxTokenKind::Attr
            } else if brace_depth == 0 {
                SyntaxTokenKind::Keyword
            } else {
                SyntaxTokenKind::Plain
            };
            push_token(out, kind, &src[start..i]);
            continue;
        }
        if b == b'{' {
            brace_depth += 1;
            push_token(out, SyntaxTokenKind::Punct, "{");
            i += 1;
            continue;
        }
        if b == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            push_token(out, SyntaxTokenKind::Punct, "}");
            i += 1;
            continue;
        }
        if b.is_ascii_punctuation() {
            push_token(out, SyntaxTokenKind::Punct, &src[i..i + 1]);
            i += 1;
            continue;
        }
        let step = next_char_len(src, i);
        push_token(out, SyntaxTokenKind::Plain, &src[i..i + step]);
        i += step;
    }
}

fn tokenize_html(src: &str, out: &mut Vec<SyntaxToken>) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        if src[i..].starts_with("<!--") {
            let end = src[i + 4..]
                .find("-->")
                .map_or(len, |rel| i + 4 + rel + 3);
            push_token(out, SyntaxTokenKind::Comment, &src[i..end]);
            i = end;
            continue;
        }
        if bytes[i] == b'<'
            && let Some(&next) = bytes.get(i + 1)
            && (next.is_ascii_alphabetic() || matches!(next, b'/' | b'!'))
        {
            if next == b'!' {
                let end = src[i..].find('>').map_or(len, |rel| i + rel + 1);
                push_token(out, SyntaxTokenKind::Keyword, &src[i..end]);
                i = end;
                continue;
            }
            if next == b'/' {
                push_token(out, SyntaxTokenKind::Punct, "</");
                i += 2;
            } else {
                push_token(out, SyntaxTokenKind::Punct, "<");
                i += 1;
            }
            let tag_start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b':'))
            {
                i += 1;
            }
            push_token(out, SyntaxTokenKind::Keyword, &src[tag_start..i]);

            // Tokenize tag attributes until `>` or `/>`.
            while i < len {
                let b = bytes[i];
                if b.is_ascii_whitespace() {
                    let ws = i;
                    while i < len && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    push_token(out, SyntaxTokenKind::Plain, &src[ws..i]);
                    continue;
                }
                if b == b'>' {
                    push_token(out, SyntaxTokenKind::Punct, ">");
                    i += 1;
                    break;
                }
                if b == b'/' && bytes.get(i + 1) == Some(&b'>') {
                    push_token(out, SyntaxTokenKind::Punct, "/>");
                    i += 2;
                    break;
                }
                if b == b'=' {
                    push_token(out, SyntaxTokenKind::Punct, "=");
                    i += 1;
                    continue;
                }
                if matches!(b, b'"' | b'\'') {
                    let end = scan_quoted(src, i, b, true);
                    push_token(out, SyntaxTokenKind::String, &src[i..end]);
                    i = end;
                    continue;
                }
                if b.is_ascii_alphabetic() || b == b'_' {
                    let attr_start = i;
                    while i < len
                        && (bytes[i].is_ascii_alphanumeric()
                            || matches!(bytes[i], b'-' | b'_' | b':'))
                    {
                        i += 1;
                    }
                    push_token(out, SyntaxTokenKind::Attr, &src[attr_start..i]);
                    continue;
                }
                let step = next_char_len(src, i);
                push_token(out, SyntaxTokenKind::Punct, &src[i..i + step]);
                i += step;
            }
            continue;
        }
        let step = next_char_len(src, i);
        push_token(out, SyntaxTokenKind::Plain, &src[i..i + step]);
        i += step;
    }
}

fn tokenize_markdown(src: &str, out: &mut Vec<SyntaxToken>) {
    let mut in_fence = false;
    let mut pos = 0usize;
    let len = src.len();

    while pos < len {
        let line_end = src[pos..].find('\n').map_or(len, |rel| pos + rel);
        let line = &src[pos..line_end];
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            push_token(out, SyntaxTokenKind::Comment, line);
            in_fence = !in_fence;
        } else if in_fence {
            push_token(out, SyntaxTokenKind::String, line);
        } else if trimmed.starts_with('#')
            && trimmed.bytes().take_while(|&b| b == b'#').count() <= 6
            && trimmed
                .as_bytes()
                .get(trimmed.bytes().take_while(|&b| b == b'#').count())
                == Some(&b' ')
        {
            push_token(out, SyntaxTokenKind::Keyword, line);
        } else if trimmed.starts_with("> ") {
            push_token(out, SyntaxTokenKind::Comment, line);
        } else {
            tokenize_markdown_inline(line, out);
        }

        if line_end < len {
            push_token(out, SyntaxTokenKind::Plain, "\n");
            pos = line_end + 1;
        } else {
            pos = len;
        }
    }
}

fn tokenize_markdown_inline(line: &str, out: &mut Vec<SyntaxToken>) {
    let mut rest = line;
    if let Some(ws_end) = rest.find(|c: char| !c.is_ascii_whitespace()) {
        if ws_end > 0 {
            push_token(out, SyntaxTokenKind::Plain, &rest[..ws_end]);
            rest = &rest[ws_end..];
        }
        if rest.starts_with("- ") || rest.starts_with("* ") {
            push_token(out, SyntaxTokenKind::Punct, &rest[..2]);
            rest = &rest[2..];
        }
    }

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            push_token(out, SyntaxTokenKind::String, &rest[..end + 2]);
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            push_token(out, SyntaxTokenKind::Keyword, &rest[..end + 4]);
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some(mid) = after.find("](")
            && let Some(close) = after[mid + 2..].find(')')
        {
            push_token(out, SyntaxTokenKind::Punct, "[");
            push_token(out, SyntaxTokenKind::Function, &after[..mid]);
            push_token(out, SyntaxTokenKind::Punct, "](");
            push_token(
                out,
                SyntaxTokenKind::String,
                &after[mid + 2..mid + 2 + close],
            );
            push_token(out, SyntaxTokenKind::Punct, ")");
            rest = &after[mid + 2 + close + 1..];
            continue;
        }
        let step = next_char_len(rest, 0);
        let next = rest[step..]
            .find(['`', '*', '['])
            .map_or(rest.len(), |idx| step + idx);
        push_token(out, SyntaxTokenKind::Plain, &rest[..next]);
        rest = &rest[next..];
    }
}
