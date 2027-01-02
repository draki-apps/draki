use proc_macro::{Delimiter, Spacing, Span, TokenStream, TokenTree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttrScope {
    Model,
    Actions,
    Enum,
}

impl AttrScope {
    #[inline]
    pub(crate) const fn macro_name(self) -> &'static str {
        match self {
            Self::Model => "#[draki_model]",
            Self::Actions => "#[draki_actions]",
            Self::Enum => "#[draki_enum]",
        }
    }
}

/// Multi-token span range (`start..=end`), mirroring `syn::Error::new_spanned` so `rustc`
/// underlines the full offending token slice without requiring external dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SpanRange<S: Copy> {
    pub(crate) start: S,
    pub(crate) end: S,
}

impl<S: Copy> SpanRange<S> {
    #[inline]
    pub(crate) const fn single(span: S) -> Self {
        Self {
            start: span,
            end: span,
        }
    }

    #[inline]
    pub(crate) const fn new(start: S, end: S) -> Self {
        Self { start, end }
    }

    #[inline]
    pub(crate) fn from_slice(tokens: &[SpannedToken<S>], fallback: S) -> Self {
        match (tokens.first(), tokens.last()) {
            (Some(first), Some(last)) => Self {
                start: first.span,
                end: last.span,
            },
            _ => Self::single(fallback),
        }
    }
}

pub(crate) type Diagnostic<S> = (String, SpanRange<S>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpannedToken<S: Copy> {
    pub(crate) kind: SpannedTokenKind<S>,
    pub(crate) span: S,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SpannedTokenKind<S: Copy> {
    Ident(String),
    Punct {
        ch: char,
        joint: bool,
    },
    Literal(String),
    Group {
        delimiter: char,
        tokens: Vec<SpannedToken<S>>,
    },
}

impl<S: Copy> SpannedToken<S> {
    pub(crate) fn display_text(&self) -> String {
        match &self.kind {
            SpannedTokenKind::Ident(s) | SpannedTokenKind::Literal(s) => s.clone(),
            SpannedTokenKind::Punct { ch, .. } => ch.to_string(),
            SpannedTokenKind::Group { delimiter, tokens } => {
                let close = match delimiter {
                    '(' => ')',
                    '[' => ']',
                    '{' => '}',
                    other => *other,
                };
                let inner = format_spanned_tokens(tokens);
                format!("{delimiter}{inner}{close}")
            }
        }
    }
}

pub(crate) fn format_spanned_tokens<S: Copy>(tokens: &[SpannedToken<S>]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev_joint = matches!(
                tokens.get(idx - 1),
                Some(SpannedToken {
                    kind: SpannedTokenKind::Punct { joint: true, .. },
                    ..
                })
            );
            if !prev_joint {
                out.push(' ');
            }
        }
        out.push_str(&tok.display_text());
    }
    out
}

/// Formats Rust type tokens compactly for human-readable compile diagnostics
/// (e.g. `Option<bool>`, `&'a mut str`, `::core::option::Option<i32>`).
pub(crate) fn format_type_tokens<S: Copy>(tokens: &[SpannedToken<S>]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev = &tokens[idx - 1].kind;
            let curr = &tok.kind;
            let omit_space = matches!(prev, SpannedTokenKind::Punct { joint: true, .. })
                || matches!(
                    prev,
                    SpannedTokenKind::Punct {
                        ch: ':' | '<' | '&' | '\'' | '*',
                        ..
                    }
                )
                || matches!(
                    curr,
                    SpannedTokenKind::Punct {
                        ch: ':' | '<' | '>' | ',' | ';',
                        ..
                    } | SpannedTokenKind::Group { delimiter: '(', .. }
                );
            if !omit_space {
                out.push(' ');
            }
        }
        match &tok.kind {
            SpannedTokenKind::Ident(s) | SpannedTokenKind::Literal(s) => out.push_str(s),
            SpannedTokenKind::Punct { ch, .. } => out.push(*ch),
            SpannedTokenKind::Group { delimiter, tokens } => {
                let close = match delimiter {
                    '(' => ')',
                    '[' => ']',
                    '{' => '}',
                    other => *other,
                };
                out.push(*delimiter);
                out.push_str(&format_type_tokens(tokens));
                out.push(close);
            }
        }
    }
    out
}

/// Collects a `TokenStream` into `SpannedToken`s while flattening invisible `Delimiter::None`
/// hygiene groups produced by `macro_rules!` metavariables (`$item`, `$vis`, `$ty`, `$lit`, `$meta`).
pub(crate) fn collect_spanned_tokens(stream: TokenStream) -> Vec<SpannedToken<Span>> {
    let mut out = Vec::new();
    extend_spanned_tokens(stream, &mut out);
    out
}

fn extend_spanned_tokens(stream: TokenStream, out: &mut Vec<SpannedToken<Span>>) {
    for tt in stream {
        match tt {
            TokenTree::Ident(id) => out.push(SpannedToken {
                kind: SpannedTokenKind::Ident(id.to_string()),
                span: id.span(),
            }),
            TokenTree::Punct(p) => out.push(SpannedToken {
                kind: SpannedTokenKind::Punct {
                    ch: p.as_char(),
                    joint: p.spacing() == Spacing::Joint,
                },
                span: p.span(),
            }),
            TokenTree::Literal(lit) => out.push(SpannedToken {
                kind: SpannedTokenKind::Literal(lit.to_string()),
                span: lit.span(),
            }),
            TokenTree::Group(g) => match g.delimiter() {
                Delimiter::None => {
                    extend_spanned_tokens(g.stream(), out);
                }
                Delimiter::Parenthesis => out.push(SpannedToken {
                    kind: SpannedTokenKind::Group {
                        delimiter: '(',
                        tokens: collect_spanned_tokens(g.stream()),
                    },
                    span: g.span(),
                }),
                Delimiter::Bracket => out.push(SpannedToken {
                    kind: SpannedTokenKind::Group {
                        delimiter: '[',
                        tokens: collect_spanned_tokens(g.stream()),
                    },
                    span: g.span(),
                }),
                Delimiter::Brace => out.push(SpannedToken {
                    kind: SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: collect_spanned_tokens(g.stream()),
                    },
                    span: g.span(),
                }),
            },
        }
    }
}

#[inline]
pub(crate) fn strip_raw_ident(name: &str) -> (&str, bool) {
    match name.strip_prefix("r#") {
        Some(rest) => (rest, true),
        None => (name, false),
    }
}

#[inline]
pub(crate) fn non_raw_ident<S: Copy>(tok: &SpannedToken<S>) -> Option<&str> {
    let SpannedTokenKind::Ident(name) = &tok.kind else {
        return None;
    };
    let (plain, is_raw) = strip_raw_ident(name);
    (!is_raw).then_some(plain)
}

#[inline]
fn hex_nibble_char(ch: char) -> Option<u32> {
    match ch {
        '0'..='9' => Some(u32::from(ch) - u32::from('0')),
        'a'..='f' => Some(u32::from(ch) - u32::from('a') + 10),
        'A'..='F' => Some(u32::from(ch) - u32::from('A') + 10),
        _ => None,
    }
}

pub(crate) fn parse_string_literal(raw: &str) -> Option<String> {
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        let inner = raw.get(1..raw.len() - 1)?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '0' => out.push('\0'),
                    '\n' => {
                        while matches!(chars.peek(), Some(' ' | '\t' | '\n' | '\r')) {
                            let _ = chars.next();
                        }
                    }
                    '\r' if chars.peek() == Some(&'\n') => {
                        let _ = chars.next();
                        while matches!(chars.peek(), Some(' ' | '\t' | '\n' | '\r')) {
                            let _ = chars.next();
                        }
                    }
                    'x' => {
                        let hi = hex_nibble_char(chars.next()?)?;
                        let lo = hex_nibble_char(chars.next()?)?;
                        let code = (hi << 4) | lo;
                        if code > 0x7f {
                            return None;
                        }
                        out.push(char::from_u32(code)?);
                    }
                    'u' => {
                        if chars.next()? != '{' {
                            return None;
                        }
                        let mut code: u32 = 0;
                        let mut digits = 0usize;
                        let mut closed = false;
                        for esc_ch in chars.by_ref() {
                            if esc_ch == '}' {
                                closed = true;
                                break;
                            }
                            if esc_ch == '_' {
                                if digits == 0 {
                                    return None;
                                }
                                continue;
                            }
                            let nib = hex_nibble_char(esc_ch)?;
                            digits += 1;
                            if digits > 6 {
                                return None;
                            }
                            code = (code << 4) | nib;
                        }
                        if !closed || digits == 0 {
                            return None;
                        }
                        out.push(char::from_u32(code)?);
                    }
                    _ => return None,
                }
            } else if ch == '"' {
                return None;
            } else {
                out.push(ch);
            }
        }
        return Some(out);
    }

    if let Some(after_r) = raw.strip_prefix('r') {
        let hashes = after_r.bytes().take_while(|&b| b == b'#').count();
        let rest = after_r.get(hashes..)?;
        let suffix = format!("\"{}", "#".repeat(hashes));
        if rest.starts_with('"') && rest.ends_with(&suffix) && rest.len() > suffix.len() {
            let inner = rest.get(1..rest.len() - suffix.len())?;
            if !inner.contains(&suffix) {
                return Some(inner.to_string());
            }
        }
    }

    None
}

pub(crate) fn is_ident_body(name: &str) -> bool {
    if name.is_empty() || name == "_" {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let valid_start =
        first.is_ascii_alphabetic() || first == '_' || (!first.is_ascii() && first.is_alphabetic());
    if !valid_start {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && c.is_alphanumeric()))
}

pub(crate) fn is_rust_strict_or_reserved_keyword(name: &str) -> bool {
    matches!(
        name,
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
            | "gen"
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
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    )
}

pub(crate) fn is_forbidden_raw_ident(raw_body: &str) -> bool {
    matches!(raw_body, "_" | "crate" | "self" | "super" | "Self")
}

pub(crate) fn validate_then_ident(target: &str) -> Result<(), String> {
    if let Some(raw_body) = target.strip_prefix("r#") {
        if is_forbidden_raw_ident(raw_body) {
            return Err(format!(
                "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier (`{raw_body}` cannot be used as a raw identifier)"
            ));
        }
        if !is_ident_body(raw_body) {
            return Err(format!(
                "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier"
            ));
        }
        return Ok(());
    }

    if !is_ident_body(target) {
        return Err(format!(
            "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier"
        ));
    }

    if is_rust_strict_or_reserved_keyword(target) {
        if is_forbidden_raw_ident(target) {
            return Err(format!(
                "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier (Rust keyword `{target}` cannot be a method name)"
            ));
        }
        return Err(format!(
            "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier (Rust keyword; use `r#{target}` instead)"
        ));
    }

    Ok(())
}

/// Returns `true` if `tokens[idx]` is a single `:` separator rather than half of `::`.
pub(crate) fn is_single_colon_at<S: Copy>(tokens: &[SpannedToken<S>], idx: usize) -> bool {
    let Some(SpannedToken {
        kind: SpannedTokenKind::Punct { ch: ':', joint },
        ..
    }) = tokens.get(idx)
    else {
        return false;
    };
    if *joint
        && matches!(
            tokens.get(idx + 1),
            Some(SpannedToken {
                kind: SpannedTokenKind::Punct { ch: ':', .. },
                ..
            })
        )
    {
        return false;
    }
    if idx > 0
        && matches!(
            tokens.get(idx - 1),
            Some(SpannedToken {
                kind: SpannedTokenKind::Punct {
                    ch: ':',
                    joint: true
                },
                ..
            })
        )
    {
        return false;
    }
    true
}

pub(crate) fn update_angle_depth<S: Copy>(
    tokens: &[SpannedToken<S>],
    idx: usize,
    angle_depth: &mut usize,
) {
    match tokens[idx].kind {
        SpannedTokenKind::Punct { ch: '<', .. } => {
            *angle_depth += 1;
        }
        SpannedTokenKind::Punct { ch: '>', .. } => {
            let is_arrow = idx > 0
                && matches!(
                    tokens[idx - 1].kind,
                    SpannedTokenKind::Punct {
                        ch: '-',
                        joint: true
                    }
                );
            if !is_arrow {
                *angle_depth = angle_depth.saturating_sub(1);
            }
        }
        _ => {}
    }
}

pub(crate) fn unwrap_paren_type_tokens<S: Copy>(
    mut tokens: &[SpannedToken<S>],
) -> &[SpannedToken<S>] {
    for _ in 0..8 {
        if let [
            SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '(',
                        tokens: inner,
                    },
                ..
            },
        ] = tokens
            && !inner.is_empty()
            && !inner
                .iter()
                .any(|t| matches!(t.kind, SpannedTokenKind::Punct { ch: ',', .. }))
        {
            tokens = inner;
        } else {
            break;
        }
    }
    tokens
}

pub(crate) fn is_double_colon<S: Copy>(a: &SpannedToken<S>, b: &SpannedToken<S>) -> bool {
    matches!(
        (&a.kind, &b.kind),
        (
            SpannedTokenKind::Punct {
                ch: ':',
                joint: true
            },
            SpannedTokenKind::Punct { ch: ':', .. }
        )
    )
}

/// Checks whether a field type token slice is `bool` (including `r#bool` and
/// `[::]{core,std}::primitive::bool` for `#![no_implicit_prelude]` callers).
pub(crate) fn is_bool_type_tokens<S: Copy>(raw_tokens: &[SpannedToken<S>]) -> bool {
    let mut tokens = unwrap_paren_type_tokens(raw_tokens);
    if tokens.len() >= 2 && is_double_colon(&tokens[0], &tokens[1]) {
        tokens = &tokens[2..];
    }
    match tokens {
        [
            SpannedToken {
                kind: SpannedTokenKind::Ident(id),
                ..
            },
        ] => strip_raw_ident(id).0 == "bool",
        [root, c1, c2, prim, c3, c4, leaf]
            if is_double_colon(c1, c2) && is_double_colon(c3, c4) =>
        {
            matches!(non_raw_ident(root), Some("core" | "std"))
                && non_raw_ident(prim) == Some("primitive")
                && matches!(&leaf.kind, SpannedTokenKind::Ident(id) if strip_raw_ident(id).0 == "bool")
        }
        _ => false,
    }
}

/// Checks whether a parameter type on `#[draki(on_plugin_event = "...")]` is an unambiguously
/// non-`String` built-in type (e.g. `&str`, integer/bool/float scalar, tuple, slice, or standard
/// generic container), while permitting `String`, `[::]{std,alloc}::string::String`, and type aliases.
pub(crate) fn is_disallowed_plugin_event_param_type<S: Copy>(
    raw_tokens: &[SpannedToken<S>],
) -> bool {
    let mut tokens = unwrap_paren_type_tokens(raw_tokens);
    if tokens.is_empty() {
        return false;
    }
    match &tokens[0].kind {
        SpannedTokenKind::Punct {
            ch: '&' | '*' | '!',
            ..
        }
        | SpannedTokenKind::Group {
            delimiter: '(' | '[',
            ..
        } => return true,
        SpannedTokenKind::Ident(_)
            if matches!(
                non_raw_ident(&tokens[0]),
                Some("impl" | "dyn" | "fn" | "unsafe" | "extern" | "for")
            ) =>
        {
            return true;
        }
        _ => {}
    }

    if tokens.len() >= 2 && is_double_colon(&tokens[0], &tokens[1]) {
        tokens = &tokens[2..];
    }

    let mut idx = 0usize;
    let mut last_ident: Option<&str> = None;
    while idx < tokens.len() {
        match &tokens[idx].kind {
            SpannedTokenKind::Ident(id) => {
                last_ident = Some(strip_raw_ident(id).0);
                idx += 1;
                if idx < tokens.len() {
                    if idx + 1 < tokens.len() && is_double_colon(&tokens[idx], &tokens[idx + 1]) {
                        idx += 2;
                        if matches!(
                            tokens.get(idx),
                            Some(SpannedToken {
                                kind: SpannedTokenKind::Punct { ch: '<', .. },
                                ..
                            })
                        ) {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            _ => return true,
        }
    }

    let has_generics = tokens
        .get(idx)
        .is_some_and(|t| matches!(t.kind, SpannedTokenKind::Punct { ch: '<', .. }));
    if idx < tokens.len() && !has_generics {
        return true;
    }

    let Some(leaf) = last_ident else {
        return true;
    };

    if has_generics {
        return matches!(
            leaf,
            "String"
                | "Option"
                | "Vec"
                | "VecDeque"
                | "Result"
                | "Box"
                | "Rc"
                | "Arc"
                | "Cow"
                | "BTreeMap"
                | "BTreeSet"
                | "HashMap"
                | "HashSet"
                | "Pin"
                | "Cell"
                | "RefCell"
                | "Mutex"
                | "RwLock"
        );
    }

    matches!(
        leaf,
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
            | "CStr"
            | "CString"
            | "OsStr"
            | "OsString"
            | "Path"
            | "PathBuf"
    )
}
