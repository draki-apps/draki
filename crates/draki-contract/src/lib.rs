//! Zero-dependency marker proc-macros for Draki Rust-owned ViewModels & Actions.
//!
//! - [`draki_model`] validates and strips `#[draki(...)]` field attributes (`set`, `toggle`)
//!   after `draki build` reads them to generate typed `.draki/*.gen.ts` bindings and Rust `Message`/`update()`.
//! - [`draki_actions`] validates and strips `#[draki(...)]` method attributes
//!   (`on_mount`, `then = "<ident>"`, `on_plugin_event = "<plugin>:<kind>"`).
//! - [`draki_enum`] marks a unit-variant Rust enum for TS union export and `AsRef<str>` generation,
//!   rejecting unsupported `#[draki(...)]` helper attributes and payload variants.

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AttrScope {
    Model,
    Actions,
    Enum,
}

impl AttrScope {
    fn macro_name(self) -> &'static str {
        match self {
            Self::Model => "#[draki_model]",
            Self::Actions => "#[draki_actions]",
            Self::Enum => "#[draki_enum]",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AttrToken {
    Ident(String),
    Punct {
        ch: char,
        joint: bool,
    },
    Literal(String),
    Group {
        delimiter: char,
        tokens: Vec<AttrToken>,
    },
}

impl AttrToken {
    fn display_text(&self) -> String {
        match self {
            Self::Ident(s) | Self::Literal(s) => s.clone(),
            Self::Punct { ch, .. } => ch.to_string(),
            Self::Group { delimiter, tokens } => {
                let close = match delimiter {
                    '(' => ')',
                    '[' => ']',
                    '{' => '}',
                    other => *other,
                };
                let inner = format_tokens(tokens);
                format!("{delimiter}{inner}{close}")
            }
        }
    }
}

#[derive(Debug, Clone)]
struct SpannedToken<S: Copy> {
    kind: SpannedTokenKind<S>,
    span: S,
}

#[derive(Debug, Clone)]
enum SpannedTokenKind<S: Copy> {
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
    fn to_attr_token(&self) -> AttrToken {
        match &self.kind {
            SpannedTokenKind::Ident(s) => AttrToken::Ident(s.clone()),
            SpannedTokenKind::Punct { ch, joint } => AttrToken::Punct {
                ch: *ch,
                joint: *joint,
            },
            SpannedTokenKind::Literal(s) => AttrToken::Literal(s.clone()),
            SpannedTokenKind::Group { delimiter, tokens } => AttrToken::Group {
                delimiter: *delimiter,
                tokens: tokens.iter().map(Self::to_attr_token).collect(),
            },
        }
    }
}

fn format_tokens(tokens: &[AttrToken]) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if idx > 0 {
            let prev_joint = matches!(
                tokens.get(idx - 1),
                Some(AttrToken::Punct { joint: true, .. })
            );
            if !prev_joint {
                out.push(' ');
            }
        }
        out.push_str(&tok.display_text());
    }
    out
}

fn collect_spanned_tokens(stream: TokenStream) -> Vec<SpannedToken<Span>> {
    stream
        .into_iter()
        .map(|tt| match tt {
            TokenTree::Ident(id) => SpannedToken {
                kind: SpannedTokenKind::Ident(id.to_string()),
                span: id.span(),
            },
            TokenTree::Punct(p) => SpannedToken {
                kind: SpannedTokenKind::Punct {
                    ch: p.as_char(),
                    joint: p.spacing() == Spacing::Joint,
                },
                span: p.span(),
            },
            TokenTree::Literal(lit) => SpannedToken {
                kind: SpannedTokenKind::Literal(lit.to_string()),
                span: lit.span(),
            },
            TokenTree::Group(g) => {
                let delimiter = match g.delimiter() {
                    Delimiter::Parenthesis => '(',
                    Delimiter::Bracket => '[',
                    Delimiter::Brace => '{',
                    Delimiter::None => ' ',
                };
                SpannedToken {
                    kind: SpannedTokenKind::Group {
                        delimiter,
                        tokens: collect_spanned_tokens(g.stream()),
                    },
                    span: g.span(),
                }
            }
        })
        .collect()
}

#[inline]
fn strip_raw_ident(name: &str) -> (&str, bool) {
    match name.strip_prefix("r#") {
        Some(rest) => (rest, true),
        None => (name, false),
    }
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

fn parse_string_literal(raw: &str) -> Option<String> {
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        let inner = &raw[1..raw.len() - 1];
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
        let rest = &after_r[hashes..];
        let suffix = format!("\"{}", "#".repeat(hashes));
        if rest.starts_with('"') && rest.ends_with(&suffix) && rest.len() > suffix.len() {
            return Some(rest[1..rest.len() - suffix.len()].to_string());
        }
    }

    None
}

fn is_ident_body(name: &str) -> bool {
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

fn is_rust_strict_or_reserved_keyword(name: &str) -> bool {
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

fn is_forbidden_raw_ident(raw_body: &str) -> bool {
    matches!(raw_body, "_" | "crate" | "self" | "super" | "Self")
}

fn validate_then_ident(target: &str) -> Result<(), String> {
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

#[cfg(test)]
fn is_valid_rust_ident(name: &str) -> bool {
    validate_then_ident(name).is_ok()
}

fn split_comma_items(tokens: &[AttrToken]) -> Result<Vec<&[AttrToken]>, String> {
    if tokens.is_empty() {
        return Err("expected at least one argument inside #[draki(...)]".to_string());
    }
    let mut items = Vec::new();
    let mut start = 0;
    for (idx, tok) in tokens.iter().enumerate() {
        if matches!(tok, AttrToken::Punct { ch: ',', .. }) {
            let slice = &tokens[start..idx];
            if slice.is_empty() {
                return Err("unexpected empty item before `,` in #[draki(...)]".to_string());
            }
            items.push(slice);
            start = idx + 1;
        }
    }
    if start < tokens.len() {
        items.push(&tokens[start..]);
    }
    Ok(items)
}

fn extract_draki_items(
    scope: AttrScope,
    bracket_tokens: &[AttrToken],
) -> Result<Vec<&[AttrToken]>, String> {
    let scope_name = scope.macro_name();
    let Some((_, rest)) = bracket_tokens.split_first() else {
        return Err(format!(
            "invalid #[draki] attribute on {scope_name}: expected parenthesized arguments #[draki(...)]"
        ));
    };
    let inner = match rest {
        [
            AttrToken::Group {
                delimiter: '(',
                tokens,
            },
        ] => tokens,
        [] => {
            return Err(format!(
                "invalid #[draki] attribute on {scope_name}: expected parenthesized arguments #[draki(...)]"
            ));
        }
        _ => {
            return Err(format!(
                "invalid #[draki{}] attribute on {scope_name}: expected #[draki(...)]",
                format_tokens(rest)
            ));
        }
    };
    split_comma_items(inner).map_err(|reason| format!("{reason} on {scope_name}"))
}

fn validate_model_items(items: &[&[AttrToken]]) -> Result<(), String> {
    let mut saw_set = false;
    let mut saw_toggle = false;
    for item in items {
        match item {
            [AttrToken::Ident(name)] if strip_raw_ident(name).0 == "set" => {
                if saw_set {
                    return Err(
                        "duplicate `set` in #[draki(...)] attribute on #[draki_model]".to_string(),
                    );
                }
                saw_set = true;
            }
            [AttrToken::Ident(name)] if strip_raw_ident(name).0 == "toggle" => {
                if saw_toggle {
                    return Err(
                        "duplicate `toggle` in #[draki(...)] attribute on #[draki_model]"
                            .to_string(),
                    );
                }
                saw_toggle = true;
            }
            _ => {
                return Err(format!(
                    "invalid #[draki(...)] attribute `{}` on #[draki_model]; expected `set` or `toggle`",
                    format_tokens(item)
                ));
            }
        }
    }
    Ok(())
}

fn validate_plugin_event_spec(spec: &str) -> Result<(), String> {
    let Some((plugin, kind)) = spec.split_once(':') else {
        return Err(format!(
            "invalid #[draki(on_plugin_event = \"{spec}\")] attribute on #[draki_actions]; expected `\"<plugin>:<kind>\"` containing `:`"
        ));
    };
    if plugin.is_empty() {
        return Err(format!(
            "invalid #[draki(on_plugin_event = \"{spec}\")] attribute on #[draki_actions]; plugin name must be non-empty"
        ));
    }
    if kind.is_empty() {
        return Err(format!(
            "invalid #[draki(on_plugin_event = \"{spec}\")] attribute on #[draki_actions]; event kind must be non-empty"
        ));
    }
    if plugin != plugin.trim() || plugin.chars().any(char::is_control) {
        return Err(format!(
            "invalid #[draki(on_plugin_event = \"{spec}\")] attribute on #[draki_actions]; plugin name must not have surrounding whitespace or control characters"
        ));
    }
    if kind != kind.trim() || kind.chars().any(char::is_control) {
        return Err(format!(
            "invalid #[draki(on_plugin_event = \"{spec}\")] attribute on #[draki_actions]; event kind must not have surrounding whitespace or control characters"
        ));
    }
    Ok(())
}

fn actions_attr_expected() -> &'static str {
    "expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
}

fn validate_actions_items(items: &[&[AttrToken]]) -> Result<(), String> {
    let mut saw_on_mount = false;
    let mut saw_then = false;
    let mut saw_on_plugin_event = false;
    for item in items {
        match item {
            [AttrToken::Ident(name)] if strip_raw_ident(name).0 == "on_mount" => {
                if saw_on_mount {
                    return Err(
                        "duplicate `on_mount` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                    );
                }
                saw_on_mount = true;
            }
            [
                AttrToken::Ident(name),
                AttrToken::Punct {
                    ch: '=',
                    joint: false,
                },
                AttrToken::Literal(raw_lit),
            ] if strip_raw_ident(name).0 == "on_plugin_event" => {
                if saw_on_plugin_event {
                    return Err(
                        "duplicate `on_plugin_event` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                    );
                }
                let Some(spec) = parse_string_literal(raw_lit) else {
                    return Err(format!(
                        "invalid #[draki(on_plugin_event = {raw_lit})] attribute on #[draki_actions]; expected a string literal like `on_plugin_event = \"plugin:kind\"`"
                    ));
                };
                validate_plugin_event_spec(&spec)?;
                saw_on_plugin_event = true;
            }
            [
                AttrToken::Ident(name),
                AttrToken::Punct {
                    ch: '=',
                    joint: false,
                },
                AttrToken::Literal(raw_lit),
            ] if strip_raw_ident(name).0 == "then" => {
                if saw_then {
                    return Err(
                        "duplicate `then` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                    );
                }
                let Some(target) = parse_string_literal(raw_lit) else {
                    return Err(format!(
                        "invalid #[draki(then = {raw_lit})] attribute on #[draki_actions]; expected a string literal identifier like `then = \"on_done\"`"
                    ));
                };
                validate_then_ident(&target)?;
                saw_then = true;
            }
            _ => {
                return Err(format!(
                    "invalid #[draki(...)] attribute `{}` on #[draki_actions]; {}",
                    format_tokens(item),
                    actions_attr_expected()
                ));
            }
        }
    }
    Ok(())
}

/// Validates the token sequence inside `[ ... ]` for an attribute starting with `draki`.
fn validate_draki_bracket_tokens(
    scope: AttrScope,
    bracket_tokens: &[AttrToken],
) -> Result<(), String> {
    match scope {
        AttrScope::Enum => Err(format!(
            "#[draki(...)] helper attributes are not supported on {} items",
            scope.macro_name()
        )),
        AttrScope::Model => {
            let items = extract_draki_items(scope, bracket_tokens)?;
            validate_model_items(&items)
        }
        AttrScope::Actions => {
            let items = extract_draki_items(scope, bracket_tokens)?;
            validate_actions_items(&items)
        }
    }
}

struct PendingDraki<S: Copy> {
    tokens: Vec<AttrToken>,
    span: S,
}

fn validate_pending_group<S: Copy>(
    scope: AttrScope,
    pending: &[PendingDraki<S>],
    errors: &mut Vec<(String, S)>,
) {
    if pending.is_empty() {
        return;
    }
    let mut owned_items: Vec<Vec<AttrToken>> = Vec::new();
    let mut failed = false;
    for attr in pending {
        match extract_draki_items(scope, &attr.tokens) {
            Ok(items) => {
                for item in items {
                    owned_items.push(item.to_vec());
                }
            }
            Err(msg) => {
                errors.push((msg, attr.span));
                failed = true;
            }
        }
    }
    if failed {
        return;
    }
    if pending.len() == 1 {
        if let Err(msg) = validate_draki_bracket_tokens(scope, &pending[0].tokens) {
            errors.push((msg, pending[0].span));
        }
        return;
    }
    let refs: Vec<&[AttrToken]> = owned_items.iter().map(Vec::as_slice).collect();
    let result = match scope {
        AttrScope::Enum => Err(format!(
            "#[draki(...)] helper attributes are not supported on {} items",
            scope.macro_name()
        )),
        AttrScope::Model => validate_model_items(&refs),
        AttrScope::Actions => validate_actions_items(&refs),
    };
    if let Err(msg) = result {
        errors.push((msg, pending[0].span));
    }
}

fn is_draki_bracket<S: Copy>(bracket_tokens: &[SpannedToken<S>]) -> bool {
    matches!(
        bracket_tokens.first(),
        Some(SpannedToken {
            kind: SpannedTokenKind::Ident(id),
            ..
        }) if strip_raw_ident(id).0 == "draki"
    )
}

enum ParsedAttr<'a, S: Copy> {
    OuterDraki {
        bracket_tokens: &'a [SpannedToken<S>],
        span: S,
    },
    InnerDraki {
        span: S,
    },
    OuterOther {
        bracket_tokens: &'a [SpannedToken<S>],
    },
    InnerOther {
        bracket_tokens: &'a [SpannedToken<S>],
    },
}

fn match_attr_at<S: Copy>(
    tokens: &[SpannedToken<S>],
    idx: usize,
) -> Option<(ParsedAttr<'_, S>, usize)> {
    let SpannedTokenKind::Punct { ch: '#', .. } = tokens.get(idx)?.kind else {
        return None;
    };
    if let Some(SpannedToken {
        kind:
            SpannedTokenKind::Group {
                delimiter: '[',
                tokens: bracket_tokens,
            },
        span,
    }) = tokens.get(idx + 1)
    {
        if is_draki_bracket(bracket_tokens) {
            return Some((
                ParsedAttr::OuterDraki {
                    bracket_tokens,
                    span: *span,
                },
                2,
            ));
        }
        return Some((ParsedAttr::OuterOther { bracket_tokens }, 2));
    }
    if matches!(
        tokens.get(idx + 1),
        Some(SpannedToken {
            kind: SpannedTokenKind::Punct { ch: '!', .. },
            ..
        })
    ) && let Some(SpannedToken {
        kind:
            SpannedTokenKind::Group {
                delimiter: '[',
                tokens: bracket_tokens,
            },
        span,
    }) = tokens.get(idx + 2)
    {
        if is_draki_bracket(bracket_tokens) {
            return Some((ParsedAttr::InnerDraki { span: *span }, 3));
        }
        return Some((ParsedAttr::InnerOther { bracket_tokens }, 3));
    }
    None
}

fn reject_nested_draki_attrs<S: Copy>(
    tokens: &[SpannedToken<S>],
    message: &str,
    errors: &mut Vec<(String, S)>,
) {
    let mut i = 0usize;
    while i < tokens.len() {
        if let Some((attr, consumed)) = match_attr_at(tokens, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                    errors.push((message.to_string(), span));
                }
                ParsedAttr::OuterOther { bracket_tokens }
                | ParsedAttr::InnerOther { bracket_tokens } => {
                    reject_nested_draki_attrs(bracket_tokens, message, errors);
                }
            }
            i += consumed;
            continue;
        }
        if let SpannedTokenKind::Group { tokens: inner, .. } = &tokens[i].kind {
            reject_nested_draki_attrs(inner, message, errors);
        }
        i += 1;
    }
}

fn non_raw_ident<S: Copy>(tok: &SpannedToken<S>) -> Option<&str> {
    let SpannedTokenKind::Ident(name) = &tok.kind else {
        return None;
    };
    let (plain, is_raw) = strip_raw_ident(name);
    (!is_raw).then_some(plain)
}

fn skip_visibility<S: Copy>(
    tokens: &[SpannedToken<S>],
    mut idx: usize,
    misplaced_msg: &str,
    errors: &mut Vec<(String, S)>,
) -> usize {
    if idx < tokens.len() && non_raw_ident(&tokens[idx]) == Some("pub") {
        idx += 1;
        if let Some(SpannedToken {
            kind:
                SpannedTokenKind::Group {
                    delimiter: '(',
                    tokens: vis_inner,
                },
            ..
        }) = tokens.get(idx)
        {
            reject_nested_draki_attrs(vis_inner, misplaced_msg, errors);
            idx += 1;
        }
    }
    idx
}

fn update_angle_depth<S: Copy>(tokens: &[SpannedToken<S>], idx: usize, angle_depth: &mut usize) {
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

fn validate_model_fields<S: Copy>(fields: &[SpannedToken<S>], errors: &mut Vec<(String, S)>) {
    let misplaced_in_type = "misplaced #[draki(...)] inside field declaration on #[draki_model]; place #[draki(...)] directly before the struct field";
    let mut pending: Vec<PendingDraki<S>> = Vec::new();
    let mut i = 0usize;

    while i < fields.len() {
        while let Some((attr, consumed)) = match_attr_at(fields, i) {
            match attr {
                ParsedAttr::OuterDraki {
                    bracket_tokens,
                    span,
                } => {
                    pending.push(PendingDraki {
                        tokens: bracket_tokens
                            .iter()
                            .map(SpannedToken::to_attr_token)
                            .collect(),
                        span,
                    });
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        "inner #![draki(...)] attributes are not supported on #[draki_model]"
                            .to_string(),
                        span,
                    ));
                }
                ParsedAttr::OuterOther { bracket_tokens }
                | ParsedAttr::InnerOther { bracket_tokens } => {
                    reject_nested_draki_attrs(bracket_tokens, misplaced_in_type, errors);
                }
            }
            i += consumed;
        }

        if i >= fields.len() {
            if !pending.is_empty() {
                errors.push((
                    "dangling #[draki(...)] attribute on #[draki_model] with no following field"
                        .to_string(),
                    pending[0].span,
                ));
            }
            break;
        }

        if matches!(fields[i].kind, SpannedTokenKind::Punct { ch: ',', .. }) {
            if !pending.is_empty() {
                errors.push((
                    "dangling #[draki(...)] attribute on #[draki_model] with no following field"
                        .to_string(),
                    pending[0].span,
                ));
                pending.clear();
            }
            i += 1;
            continue;
        }

        validate_pending_group(AttrScope::Model, &pending, errors);
        pending.clear();

        let mut angle_depth = 0usize;
        let mut seen_colon = false;
        while i < fields.len() {
            if matches!(fields[i].kind, SpannedTokenKind::Punct { ch: ',', .. })
                && (!seen_colon || angle_depth == 0)
            {
                i += 1;
                break;
            }
            if let Some((attr, consumed)) = match_attr_at(fields, i) {
                match attr {
                    ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                        errors.push((misplaced_in_type.to_string(), span));
                    }
                    ParsedAttr::OuterOther { bracket_tokens }
                    | ParsedAttr::InnerOther { bracket_tokens } => {
                        reject_nested_draki_attrs(bracket_tokens, misplaced_in_type, errors);
                    }
                }
                i += consumed;
                continue;
            }
            if !seen_colon && matches!(fields[i].kind, SpannedTokenKind::Punct { ch: ':', .. }) {
                seen_colon = true;
                i += 1;
                continue;
            }
            if seen_colon {
                update_angle_depth(fields, i, &mut angle_depth);
            }
            if let SpannedTokenKind::Group { tokens: inner, .. } = &fields[i].kind {
                reject_nested_draki_attrs(inner, misplaced_in_type, errors);
            }
            i += 1;
        }
    }
}

fn validate_enum_variants<S: Copy>(variants: &[SpannedToken<S>], errors: &mut Vec<(String, S)>) {
    let unsupported_msg =
        "#[draki(...)] helper attributes are not supported on #[draki_enum] items";
    let mut i = 0usize;

    while i < variants.len() {
        while let Some((attr, consumed)) = match_attr_at(variants, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                    errors.push((unsupported_msg.to_string(), span));
                }
                ParsedAttr::OuterOther { bracket_tokens }
                | ParsedAttr::InnerOther { bracket_tokens } => {
                    reject_nested_draki_attrs(bracket_tokens, unsupported_msg, errors);
                }
            }
            i += consumed;
        }

        if i >= variants.len() {
            break;
        }

        if matches!(variants[i].kind, SpannedTokenKind::Punct { ch: ',', .. }) {
            i += 1;
            continue;
        }

        let variant_name = match &variants[i].kind {
            SpannedTokenKind::Ident(id) => Some((id.clone(), variants[i].span)),
            _ => None,
        };
        if variant_name.is_some() {
            i += 1;
        }

        if let Some((raw_variant_name, _)) = variant_name
            && let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: delimiter @ ('(' | '{'),
                        tokens: payload_tokens,
                    },
                span: payload_span,
            }) = variants.get(i)
        {
            let clean_name = strip_raw_ident(&raw_variant_name).0;
            let kind_label = if *delimiter == '(' { "tuple" } else { "struct" };
            errors.push((
                format!(
                    "#[draki_enum] only supports unit enum variants; variant `{clean_name}` cannot carry a {kind_label} payload"
                ),
                *payload_span,
            ));
            reject_nested_draki_attrs(payload_tokens, unsupported_msg, errors);
            i += 1;
        }

        while i < variants.len() {
            if matches!(variants[i].kind, SpannedTokenKind::Punct { ch: ',', .. }) {
                i += 1;
                break;
            }
            if let Some((attr, consumed)) = match_attr_at(variants, i) {
                match attr {
                    ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                        errors.push((unsupported_msg.to_string(), span));
                    }
                    ParsedAttr::OuterOther { bracket_tokens }
                    | ParsedAttr::InnerOther { bracket_tokens } => {
                        reject_nested_draki_attrs(bracket_tokens, unsupported_msg, errors);
                    }
                }
                i += consumed;
                continue;
            }
            if let SpannedTokenKind::Group { tokens: inner, .. } = &variants[i].kind {
                reject_nested_draki_attrs(inner, unsupported_msg, errors);
            }
            i += 1;
        }
    }
}

fn validate_actions_body<S: Copy>(body: &[SpannedToken<S>], errors: &mut Vec<(String, S)>) {
    let misplaced_nested = "misplaced #[draki(...)] inside method signature or body on #[draki_actions]; place #[draki(...)] on the impl method";
    let mut pending: Vec<PendingDraki<S>> = Vec::new();
    let mut i = 0usize;

    while i < body.len() {
        while let Some((attr, consumed)) = match_attr_at(body, i) {
            match attr {
                ParsedAttr::OuterDraki {
                    bracket_tokens,
                    span,
                } => {
                    pending.push(PendingDraki {
                        tokens: bracket_tokens
                            .iter()
                            .map(SpannedToken::to_attr_token)
                            .collect(),
                        span,
                    });
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        "inner #![draki(...)] attributes are not supported on #[draki_actions]"
                            .to_string(),
                        span,
                    ));
                }
                ParsedAttr::OuterOther { bracket_tokens }
                | ParsedAttr::InnerOther { bracket_tokens } => {
                    reject_nested_draki_attrs(bracket_tokens, misplaced_nested, errors);
                }
            }
            i += consumed;
        }

        if i >= body.len() {
            if !pending.is_empty() {
                errors.push((
                    "dangling #[draki(...)] attribute on #[draki_actions] with no following method"
                        .to_string(),
                    pending[0].span,
                ));
            }
            break;
        }

        let mut cursor = skip_visibility(body, i, misplaced_nested, errors);
        let mut saw_async = false;
        while cursor < body.len() {
            match non_raw_ident(&body[cursor]) {
                Some("default" | "unsafe") => {
                    cursor += 1;
                }
                Some("async") => {
                    saw_async = true;
                    cursor += 1;
                }
                Some("const") => {
                    let next_kw = body.get(cursor + 1).and_then(non_raw_ident);
                    if matches!(next_kw, Some("fn" | "unsafe" | "async" | "extern")) {
                        cursor += 1;
                    } else {
                        break;
                    }
                }
                Some("extern") => {
                    cursor += 1;
                    if matches!(
                        body.get(cursor),
                        Some(SpannedToken {
                            kind: SpannedTokenKind::Literal(_),
                            ..
                        })
                    ) {
                        cursor += 1;
                    }
                }
                _ => break,
            }
        }

        let is_fn = body.get(cursor).and_then(non_raw_ident) == Some("fn");
        if is_fn {
            validate_pending_group(AttrScope::Actions, &pending, errors);
            if !pending.is_empty() && saw_async {
                errors.push((
                    "invalid #[draki(...)] on `async fn` in #[draki_actions]; async methods borrow `self` across `.await` — return `impl Future<Output = ...> + Send + 'static` from a synchronous `fn` with `#[draki(then = \"...\")]` instead".to_string(),
                    pending[0].span,
                ));
            }
            pending.clear();
            i = cursor + 1;
        } else {
            if !pending.is_empty() {
                errors.push((
                    "#[draki(...)] helper attributes on #[draki_actions] can only be placed on `fn` methods"
                        .to_string(),
                    pending[0].span,
                ));
                pending.clear();
            }
            i = cursor;
        }

        let mut angle_depth = 0usize;
        while i < body.len() {
            if let Some((attr, consumed)) = match_attr_at(body, i) {
                match attr {
                    ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                        errors.push((misplaced_nested.to_string(), span));
                    }
                    ParsedAttr::OuterOther { bracket_tokens }
                    | ParsedAttr::InnerOther { bracket_tokens } => {
                        reject_nested_draki_attrs(bracket_tokens, misplaced_nested, errors);
                    }
                }
                i += consumed;
                continue;
            }
            update_angle_depth(body, i, &mut angle_depth);
            match &body[i].kind {
                SpannedTokenKind::Punct { ch: ';', .. } if angle_depth == 0 => {
                    i += 1;
                    break;
                }
                SpannedTokenKind::Group {
                    delimiter: '{',
                    tokens: inner,
                } if angle_depth == 0 => {
                    reject_nested_draki_attrs(inner, misplaced_nested, errors);
                    i += 1;
                    break;
                }
                SpannedTokenKind::Group { tokens: inner, .. } => {
                    reject_nested_draki_attrs(inner, misplaced_nested, errors);
                }
                _ => {}
            }
            i += 1;
        }
    }
}

fn validate_scoped_item<S: Copy>(
    scope: AttrScope,
    tokens: &[SpannedToken<S>],
    fallback_span: S,
    errors: &mut Vec<(String, S)>,
) {
    let header_misplaced = format!(
        "misplaced #[draki(...)] on the {} header; place helper attributes on fields or methods instead",
        scope.macro_name()
    );

    if tokens.is_empty() {
        errors.push((
            format!("{} expected a Rust item", scope.macro_name()),
            fallback_span,
        ));
        return;
    }

    let mut i = 0usize;
    loop {
        while let Some((attr, consumed)) = match_attr_at(tokens, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } => {
                    errors.push((header_misplaced.clone(), span));
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        format!(
                            "inner #![draki(...)] attributes are not supported on {}",
                            scope.macro_name()
                        ),
                        span,
                    ));
                }
                ParsedAttr::OuterOther { bracket_tokens }
                | ParsedAttr::InnerOther { bracket_tokens } => {
                    reject_nested_draki_attrs(bracket_tokens, &header_misplaced, errors);
                }
            }
            i += consumed;
        }

        let after_vis = skip_visibility(tokens, i, &header_misplaced, errors);
        if after_vis != i {
            i = after_vis;
            continue;
        }

        if let Some(tok) = tokens.get(i) {
            match non_raw_ident(tok) {
                Some("default" | "unsafe" | "async" | "auto") => {
                    i += 1;
                    continue;
                }
                Some("const") => {
                    let next_kw = tokens.get(i + 1).and_then(non_raw_ident);
                    if matches!(next_kw, Some("fn" | "unsafe" | "async" | "extern")) {
                        i += 1;
                        continue;
                    }
                }
                Some("extern") => {
                    let after_lit = if matches!(
                        tokens.get(i + 1),
                        Some(SpannedToken {
                            kind: SpannedTokenKind::Literal(_),
                            ..
                        })
                    ) {
                        i + 2
                    } else {
                        i + 1
                    };
                    if tokens.get(after_lit).and_then(non_raw_ident) == Some("fn") {
                        i = after_lit;
                        continue;
                    }
                }
                _ => {}
            }
        }
        break;
    }

    let Some(kw_tok) = tokens.get(i) else {
        return;
    };
    let Some(item_kw) = non_raw_ident(kw_tok) else {
        errors.push((
            format!(
                "{} expected a valid Rust item declaration",
                scope.macro_name()
            ),
            kw_tok.span,
        ));
        reject_nested_draki_attrs(&tokens[i..], &header_misplaced, errors);
        return;
    };
    let kw_span = kw_tok.span;

    match scope {
        AttrScope::Model => {
            if item_kw != "struct" {
                errors.push((
                    format!(
                        "#[draki_model] can only be applied to a named-field `struct`, found `{item_kw}`"
                    ),
                    kw_span,
                ));
                reject_nested_draki_attrs(&tokens[i + 1..], &header_misplaced, errors);
                return;
            }
            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: body_tokens,
                    },
                ..
            }) = tokens.last()
            {
                reject_nested_draki_attrs(
                    &tokens[i + 1..tokens.len() - 1],
                    &header_misplaced,
                    errors,
                );
                validate_model_fields(body_tokens, errors);
            } else {
                let mut tuple_span = None;
                for tok in &tokens[i + 1..] {
                    if non_raw_ident(tok) == Some("where") {
                        break;
                    }
                    if matches!(tok.kind, SpannedTokenKind::Group { delimiter: '(', .. }) {
                        tuple_span = Some(tok.span);
                        break;
                    }
                }
                if let Some(span) = tuple_span {
                    errors.push((
                        "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a tuple struct".to_string(),
                        span,
                    ));
                } else {
                    errors.push((
                        "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a unit struct".to_string(),
                        tokens.last().map_or(kw_span, |t| t.span),
                    ));
                }
                reject_nested_draki_attrs(&tokens[i + 1..], &header_misplaced, errors);
            }
        }
        AttrScope::Enum => {
            if item_kw != "enum" {
                errors.push((
                    format!("#[draki_enum] can only be applied to an `enum`, found `{item_kw}`"),
                    kw_span,
                ));
                reject_nested_draki_attrs(&tokens[i + 1..], &header_misplaced, errors);
                return;
            }
            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: variant_tokens,
                    },
                ..
            }) = tokens.last()
            {
                reject_nested_draki_attrs(
                    &tokens[i + 1..tokens.len() - 1],
                    &header_misplaced,
                    errors,
                );
                validate_enum_variants(variant_tokens, errors);
            } else {
                errors.push((
                    "#[draki_enum] expected an `enum Name { ... }` body".to_string(),
                    kw_span,
                ));
            }
        }
        AttrScope::Actions => {
            if item_kw != "impl" {
                errors.push((
                    format!(
                        "#[draki_actions] can only be applied to an inherent `impl` block, found `{item_kw}`"
                    ),
                    kw_span,
                ));
                reject_nested_draki_attrs(&tokens[i + 1..], &header_misplaced, errors);
                return;
            }
            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: impl_body,
                    },
                ..
            }) = tokens.last()
            {
                let header_slice = &tokens[i + 1..tokens.len() - 1];
                reject_nested_draki_attrs(header_slice, &header_misplaced, errors);

                let mut angle_depth = 0usize;
                let mut in_where = false;
                for (h_idx, tok) in header_slice.iter().enumerate() {
                    update_angle_depth(header_slice, h_idx, &mut angle_depth);
                    if angle_depth == 0 {
                        if non_raw_ident(tok) == Some("where") {
                            in_where = true;
                        } else if !in_where && non_raw_ident(tok) == Some("for") {
                            errors.push((
                                "#[draki_actions] can only be applied to an inherent `impl` block, not a trait implementation (`impl Trait for Type`)".to_string(),
                                tok.span,
                            ));
                            break;
                        }
                    }
                }

                validate_actions_body(impl_body, errors);
            } else {
                errors.push((
                    "#[draki_actions] expected an `impl Type { ... }` block".to_string(),
                    kw_span,
                ));
            }
        }
    }
}

fn make_compile_error(message: &str, span: Span) -> TokenStream {
    let mut ident = Ident::new("compile_error", span);
    ident.set_span(span);
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(span);
    let mut lit = Literal::string(message);
    lit.set_span(span);
    let mut group = Group::new(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(lit)),
    );
    group.set_span(span);
    let mut semi = Punct::new(';', Spacing::Alone);
    semi.set_span(span);
    [
        TokenTree::Ident(ident),
        TokenTree::Punct(bang),
        TokenTree::Group(group),
        TokenTree::Punct(semi),
    ]
    .into_iter()
    .collect()
}

fn is_raw_or_plain_draki_group(group: &Group) -> bool {
    if group.delimiter() != Delimiter::Bracket {
        return false;
    }
    match group.stream().into_iter().next() {
        Some(TokenTree::Ident(id)) => strip_raw_ident(&id.to_string()).0 == "draki",
        _ => false,
    }
}

fn draki_attr_span_len(tokens: &[TokenTree], idx: usize) -> Option<usize> {
    let TokenTree::Punct(p) = tokens.get(idx)? else {
        return None;
    };
    if p.as_char() != '#' {
        return None;
    }
    if let Some(TokenTree::Group(g)) = tokens.get(idx + 1)
        && is_raw_or_plain_draki_group(g)
    {
        return Some(2);
    }
    if let Some(TokenTree::Punct(bang)) = tokens.get(idx + 1)
        && bang.as_char() == '!'
        && let Some(TokenTree::Group(g)) = tokens.get(idx + 2)
        && is_raw_or_plain_draki_group(g)
    {
        return Some(3);
    }
    None
}

fn strip_draki_tokens(tokens: &[TokenTree]) -> TokenStream {
    let mut out: Vec<TokenTree> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        if let Some(consumed) = draki_attr_span_len(tokens, i) {
            i += consumed;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(group) => {
                let inner_vec: Vec<TokenTree> = group.stream().into_iter().collect();
                let stripped_inner = strip_draki_tokens(&inner_vec);
                let mut rebuilt = Group::new(group.delimiter(), stripped_inner);
                rebuilt.set_span(group.span());
                out.push(TokenTree::Group(rebuilt));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    out.into_iter().collect()
}

fn expand_marker_macro(scope: AttrScope, attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut errors: Vec<(String, Span)> = Vec::new();
    if let Some(first) = attr.into_iter().next() {
        errors.push((
            format!("{} does not accept attribute arguments", scope.macro_name()),
            first.span(),
        ));
    }

    let spanned = collect_spanned_tokens(item.clone());
    validate_scoped_item(scope, &spanned, Span::call_site(), &mut errors);

    let raw_tokens: Vec<TokenTree> = item.into_iter().collect();
    let stripped = strip_draki_tokens(&raw_tokens);
    if errors.is_empty() {
        return stripped;
    }

    let mut combined = TokenStream::new();
    for (msg, span) in errors {
        combined.extend(make_compile_error(&msg, span));
    }
    combined.extend(stripped);
    combined
}

/// Marks a Rust state struct as the Single Source of Truth for a Draki page or layout.
///
/// Supports raw identifier field names (`r#type`, `r#match`, etc.) alongside `#[draki(set)]`
/// and `#[draki(toggle)]`:
///
/// ```
/// use draki_contract::draki_model;
///
/// #[draki_model]
/// #[derive(Default)]
/// pub struct FilterModel {
///     #[draki(set)]
///     pub r#type: String,
///     #[draki(toggle)]
///     pub r#match: bool,
/// }
///
/// let m = FilterModel::default();
/// assert!(m.r#type.is_empty() && !m.r#match);
/// ```
///
/// Tuple structs, unit structs, non-struct items, and duplicate `#[draki(...)]` helpers fail at
/// compile time:
///
/// ```compile_fail
/// use draki_contract::draki_model;
///
/// #[draki_model]
/// pub struct TupleModel(pub i32);
/// ```
///
/// ```compile_fail
/// use draki_contract::draki_model;
///
/// #[draki_model]
/// pub struct DupSetModel {
///     #[draki(set)]
///     /// Interleaved doc comment must not mask duplicate `set`.
///     #[draki(set)]
///     pub query: String,
/// }
/// ```
#[proc_macro_attribute]
pub fn draki_model(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_marker_macro(AttrScope::Model, attr, item)
}

/// Marks an inherent `impl` block whose methods are exported as typed Draki getters or actions.
///
/// Supports raw identifier callbacks such as `#[draki(then = "r#match")]`:
///
/// ```
/// use draki_contract::{draki_actions, draki_model};
///
/// #[draki_model]
/// #[derive(Default)]
/// pub struct ActionModel {
///     pub r#type: String,
/// }
///
/// #[draki_actions]
/// impl ActionModel {
///     #[draki(on_mount, then = "r#match")]
///     pub fn r#fn(&mut self) -> String {
///         "ready".to_string()
///     }
///
///     pub fn r#match(&mut self, next: String) {
///         self.r#type = next;
///     }
/// }
///
/// let mut state = ActionModel::default();
/// let out = state.r#fn();
/// state.r#match(out);
/// assert_eq!(state.r#type, "ready");
/// ```
///
/// Bare Rust keywords in `then = "..."`, trait implementations, and `#[draki(...)]` on `async fn`
/// fail at compile time with actionable diagnostics:
///
/// ```compile_fail
/// use draki_contract::draki_actions;
///
/// pub struct S;
///
/// #[draki_actions]
/// impl S {
///     #[draki(then = "match")]
///     pub fn load(&mut self) {}
/// }
/// ```
///
/// ```compile_fail
/// use draki_contract::draki_actions;
///
/// pub struct S;
/// pub trait MyTrait { fn run(&self); }
///
/// #[draki_actions]
/// impl MyTrait for S {
///     fn run(&self) {}
/// }
/// ```
#[proc_macro_attribute]
pub fn draki_actions(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_marker_macro(AttrScope::Actions, attr, item)
}

/// Marks a unit-variant Rust enum for TypeScript string-union export and `AsRef<str>` codegen (`data-[key=val]`).
///
/// ```
/// use draki_contract::draki_enum;
///
/// #[draki_enum]
/// #[derive(Debug, PartialEq, Eq)]
/// pub enum Kind {
///     r#Type,
///     r#Match,
/// }
///
/// assert_ne!(Kind::r#Type, Kind::r#Match);
/// ```
///
/// Payload variants and `#[draki(...)]` helper attributes fail at compile time:
///
/// ```compile_fail
/// use draki_contract::draki_enum;
///
/// #[draki_enum]
/// pub enum BadEnum {
///     Unit,
///     Payload(String),
/// }
/// ```
#[proc_macro_attribute]
pub fn draki_enum(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_marker_macro(AttrScope::Enum, attr, item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ident(name: &str) -> AttrToken {
        AttrToken::Ident(name.to_string())
    }

    fn punct(ch: char) -> AttrToken {
        AttrToken::Punct { ch, joint: false }
    }

    fn punct_joint(ch: char) -> AttrToken {
        AttrToken::Punct { ch, joint: true }
    }

    fn lit(raw: &str) -> AttrToken {
        AttrToken::Literal(raw.to_string())
    }

    fn draki_parens(inner: Vec<AttrToken>) -> Vec<AttrToken> {
        vec![
            ident("draki"),
            AttrToken::Group {
                delimiter: '(',
                tokens: inner,
            },
        ]
    }

    fn s_ident(name: &str) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Ident(name.to_string()),
            span: 0,
        }
    }

    fn s_punct(ch: char) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Punct { ch, joint: false },
            span: 0,
        }
    }

    fn s_punct_joint(ch: char) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Punct { ch, joint: true },
            span: 0,
        }
    }

    fn s_lit(raw: &str) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Literal(raw.to_string()),
            span: 0,
        }
    }

    fn s_group(delimiter: char, tokens: Vec<SpannedToken<usize>>) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Group { delimiter, tokens },
            span: 0,
        }
    }

    fn s_outer_attr(inner: Vec<SpannedToken<usize>>) -> Vec<SpannedToken<usize>> {
        vec![s_punct('#'), s_group('[', inner)]
    }

    fn s_draki_attr(args: Vec<SpannedToken<usize>>) -> Vec<SpannedToken<usize>> {
        s_outer_attr(vec![s_ident("draki"), s_group('(', args)])
    }

    fn check_item(scope: AttrScope, tokens: Vec<SpannedToken<usize>>) -> Vec<String> {
        let mut errors = Vec::new();
        validate_scoped_item(scope, &tokens, 0, &mut errors);
        errors.into_iter().map(|(msg, _)| msg).collect()
    }

    #[test]
    fn draki_model_accepts_set_toggle_and_rejects_typos_empty_or_duplicates() {
        assert!(
            validate_draki_bracket_tokens(AttrScope::Model, &draki_parens(vec![ident("set")]))
                .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(AttrScope::Model, &draki_parens(vec![ident("toggle")]))
                .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Model,
                &draki_parens(vec![ident("r#set"), punct(','), ident("r#toggle")]),
            )
            .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Model,
                &draki_parens(vec![ident("toggle"), punct(',')]),
            )
            .is_ok()
        );

        let typo =
            validate_draki_bracket_tokens(AttrScope::Model, &draki_parens(vec![ident("togle")]))
                .expect_err("typo `togle` must be rejected");
        assert_eq!(
            typo,
            "invalid #[draki(...)] attribute `togle` on #[draki_model]; expected `set` or `toggle`"
        );

        let empty = validate_draki_bracket_tokens(AttrScope::Model, &draki_parens(vec![]))
            .expect_err("empty #[draki()] must be rejected");
        assert_eq!(
            empty,
            "expected at least one argument inside #[draki(...)] on #[draki_model]"
        );

        let empty_comma = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![ident("set"), punct(','), punct(','), ident("toggle")]),
        )
        .expect_err("empty comma item must be rejected");
        assert_eq!(
            empty_comma,
            "unexpected empty item before `,` in #[draki(...)] on #[draki_model]"
        );

        let leading_comma = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![punct(','), ident("set")]),
        )
        .expect_err("leading comma must be rejected");
        assert!(leading_comma.contains("unexpected empty item before `,`"));

        let bare = validate_draki_bracket_tokens(AttrScope::Model, &[ident("draki")])
            .expect_err("bare #[draki] must be rejected");
        assert_eq!(
            bare,
            "invalid #[draki] attribute on #[draki_model]: expected parenthesized arguments #[draki(...)]"
        );

        let non_paren_eq = validate_draki_bracket_tokens(
            AttrScope::Model,
            &[ident("draki"), punct('='), lit("\"x\"")],
        )
        .expect_err("non-parenthesized #[draki = \"x\"] must be rejected");
        assert_eq!(
            non_paren_eq,
            "invalid #[draki= \"x\"] attribute on #[draki_model]: expected #[draki(...)]"
        );

        let non_paren_bracket = validate_draki_bracket_tokens(
            AttrScope::Model,
            &[
                ident("draki"),
                AttrToken::Group {
                    delimiter: '[',
                    tokens: vec![ident("set")],
                },
            ],
        )
        .expect_err("bracketed #[draki[set]] must be rejected");
        assert_eq!(
            non_paren_bracket,
            "invalid #[draki[set]] attribute on #[draki_model]: expected #[draki(...)]"
        );

        let action_attr_on_model =
            validate_draki_bracket_tokens(AttrScope::Model, &draki_parens(vec![ident("on_mount")]))
                .expect_err("on_mount on model must be rejected");
        assert!(action_attr_on_model.contains("`on_mount` on #[draki_model]"));

        let kv_on_model = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![ident("set"), punct('='), ident("true")]),
        )
        .expect_err("key-value set = true must be rejected");
        assert!(kv_on_model.contains("`set = true` on #[draki_model]"));

        let dup_set = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![ident("set"), punct(','), ident("set")]),
        )
        .expect_err("duplicate set must be rejected");
        assert_eq!(
            dup_set,
            "duplicate `set` in #[draki(...)] attribute on #[draki_model]"
        );

        let dup_toggle = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![ident("toggle"), punct(','), ident("toggle")]),
        )
        .expect_err("duplicate toggle must be rejected");
        assert_eq!(
            dup_toggle,
            "duplicate `toggle` in #[draki(...)] attribute on #[draki_model]"
        );
    }

    #[test]
    fn draki_actions_accepts_on_mount_raw_ident_then_and_rejects_invalid_or_keyword_values() {
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![ident("on_mount")])
            )
            .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![ident("then"), punct('='), lit("\"on_saved\"")]),
            )
            .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![
                    ident("on_mount"),
                    punct(','),
                    ident("then"),
                    punct('='),
                    lit("r#\"on_loaded_2\"#"),
                ]),
            )
            .is_ok()
        );

        // Raw identifier callback names (`r#type`, `r#match`, `r#fn`, `r#async`) must be accepted.
        for raw_target in ["\"r#type\"", "\"r#match\"", "\"r#fn\"", "\"r#async\""] {
            assert!(
                validate_draki_bracket_tokens(
                    AttrScope::Actions,
                    &draki_parens(vec![ident("then"), punct('='), lit(raw_target)]),
                )
                .is_ok(),
                "expected raw identifier {raw_target} to be accepted"
            );
        }

        // Bare Rust keywords and forbidden raw identifiers (`r#self`, `r#crate`, `r#super`, `r#Self`, `r#_`) must fail.
        let kw_err = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("then"), punct('='), lit("\"match\"")]),
        )
        .expect_err("bare keyword `match` must be rejected");
        assert!(kw_err.contains("`match` is not a valid Rust identifier"));
        assert!(kw_err.contains("use `r#match` instead"));

        for forbidden_raw in [
            "\"r#_\"",
            "\"r#self\"",
            "\"r#Self\"",
            "\"r#super\"",
            "\"r#crate\"",
        ] {
            let err = validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![ident("then"), punct('='), lit(forbidden_raw)]),
            )
            .expect_err("forbidden raw identifier must be rejected");
            assert!(err.contains("cannot be used as a raw identifier"), "{err}");
        }

        let numeric_then = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("then"), punct('='), lit("123")]),
        )
        .expect_err("numeric then = 123 must be rejected");
        assert_eq!(
            numeric_then,
            "invalid #[draki(then = 123)] attribute on #[draki_actions]; expected a string literal identifier like `then = \"on_done\"`"
        );

        let bad_ident_then = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("then"), punct('='), lit("\"123bad\"")]),
        )
        .expect_err("non-ident string must be rejected");
        assert_eq!(
            bad_ident_then,
            "invalid #[draki(then = \"123bad\")] attribute on #[draki_actions]; `123bad` is not a valid Rust identifier"
        );

        let empty_then = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("then"), punct('='), lit("\"\"")]),
        )
        .expect_err("empty then target must be rejected");
        assert!(empty_then.contains("not a valid Rust identifier"));

        let joint_eq = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("then"),
                punct_joint('='),
                punct('='),
                lit("\"on_saved\""),
            ]),
        )
        .expect_err("joint == must be rejected");
        assert_eq!(
            joint_eq,
            "invalid #[draki(...)] attribute `then == \"on_saved\"` on #[draki_actions]; expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
        );

        let ident_rhs = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("then"), punct('='), ident("on_saved")]),
        )
        .expect_err("unquoted ident rhs must be rejected");
        assert!(ident_rhs.contains(
            "expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
        ));

        let dup_on_mount = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![ident("on_mount"), punct(','), ident("on_mount")]),
        )
        .expect_err("duplicate on_mount must be rejected");
        assert_eq!(
            dup_on_mount,
            "duplicate `on_mount` in #[draki(...)] attribute on #[draki_actions]"
        );

        let dup_then = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("then"),
                punct('='),
                lit("\"a\""),
                punct(','),
                ident("then"),
                punct('='),
                lit("\"b\""),
            ]),
        )
        .expect_err("duplicate then must be rejected");
        assert_eq!(
            dup_then,
            "duplicate `then` in #[draki(...)] attribute on #[draki_actions]"
        );

        let model_attr_on_actions =
            validate_draki_bracket_tokens(AttrScope::Actions, &draki_parens(vec![ident("toggle")]))
                .expect_err("toggle on actions must be rejected");
        assert!(model_attr_on_actions.contains("`toggle` on #[draki_actions]"));
    }

    #[test]
    fn draki_actions_accepts_on_plugin_event_and_rejects_invalid_specs() {
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![
                    ident("on_plugin_event"),
                    punct('='),
                    lit("\"spark-host:refresh-summon\""),
                ]),
            )
            .is_ok()
        );
        assert!(
            validate_draki_bracket_tokens(
                AttrScope::Actions,
                &draki_parens(vec![
                    ident("on_plugin_event"),
                    punct('='),
                    lit("\"spark-host:locale-changed\""),
                    punct(','),
                    ident("then"),
                    punct('='),
                    lit("\"on_locale\""),
                ]),
            )
            .is_ok()
        );

        let missing_colon = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\"spark-host\""),
            ]),
        )
        .expect_err("missing colon must be rejected");
        assert!(missing_colon.contains("containing `:`"));

        let empty_plugin = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\":refresh\""),
            ]),
        )
        .expect_err("empty plugin must be rejected");
        assert!(empty_plugin.contains("plugin name must be non-empty"));

        let empty_kind = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\"spark-host:\""),
            ]),
        )
        .expect_err("empty kind must be rejected");
        assert!(empty_kind.contains("event kind must be non-empty"));

        let whitespace_plugin = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\" spark-host:refresh\""),
            ]),
        )
        .expect_err("whitespace plugin must be rejected");
        assert!(whitespace_plugin.contains("surrounding whitespace"));

        let dup = validate_draki_bracket_tokens(
            AttrScope::Actions,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\"a:b\""),
                punct(','),
                ident("on_plugin_event"),
                punct('='),
                lit("\"c:d\""),
            ]),
        )
        .expect_err("duplicate on_plugin_event must be rejected");
        assert_eq!(
            dup,
            "duplicate `on_plugin_event` in #[draki(...)] attribute on #[draki_actions]"
        );

        let on_model = validate_draki_bracket_tokens(
            AttrScope::Model,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\"spark-host:refresh\""),
            ]),
        )
        .expect_err("on_plugin_event on model must be rejected");
        assert!(on_model.contains("on #[draki_model]"));

        let on_enum = validate_draki_bracket_tokens(
            AttrScope::Enum,
            &draki_parens(vec![
                ident("on_plugin_event"),
                punct('='),
                lit("\"spark-host:refresh\""),
            ]),
        )
        .expect_err("on_plugin_event on enum must be rejected");
        assert!(on_enum.contains("not supported on #[draki_enum]"));
    }

    #[test]
    fn draki_enum_rejects_all_draki_helper_attributes() {
        let err_known =
            validate_draki_bracket_tokens(AttrScope::Enum, &draki_parens(vec![ident("set")]))
                .expect_err("draki_enum must reject #[draki(set)]");
        assert_eq!(
            err_known,
            "#[draki(...)] helper attributes are not supported on #[draki_enum] items"
        );

        let err_unknown =
            validate_draki_bracket_tokens(AttrScope::Enum, &draki_parens(vec![ident("rename")]))
                .expect_err("draki_enum must reject #[draki(rename)]");
        assert_eq!(
            err_unknown,
            "#[draki(...)] helper attributes are not supported on #[draki_enum] items"
        );
    }

    #[test]
    fn string_literal_and_rust_ident_helpers_handle_boundaries_escapes_and_raw_idents() {
        assert_eq!(
            parse_string_literal("\"on_saved\"").as_deref(),
            Some("on_saved")
        );
        assert_eq!(
            parse_string_literal(r#""a\"b\\c\n\r\t\0\'""#).as_deref(),
            Some("a\"b\\c\n\r\t\0'")
        );
        assert_eq!(
            parse_string_literal(r#""\x6f\x6e\u{5f}\u{00_73}\u{61}""#).as_deref(),
            Some("on_sa")
        );
        assert_eq!(
            parse_string_literal("\"on_\\\n   saved\"").as_deref(),
            Some("on_saved")
        );
        assert_eq!(parse_string_literal(r#""\x80""#), None);
        assert_eq!(parse_string_literal(r#""\u{}""#), None);
        assert_eq!(parse_string_literal(r#""\u{_41}""#), None);
        assert_eq!(parse_string_literal(r#""\u{110000}""#), None);
        assert_eq!(
            parse_string_literal("r\"raw_fn\"").as_deref(),
            Some("raw_fn")
        );
        assert_eq!(
            parse_string_literal("r#\"raw_fn\"#").as_deref(),
            Some("raw_fn")
        );
        assert_eq!(parse_string_literal("r##\"\"##").as_deref(), Some(""));
        assert_eq!(parse_string_literal("r#\"mismatched\"##"), None);
        assert_eq!(parse_string_literal("r#\"unclosed"), None);
        assert_eq!(parse_string_literal("\"bad\\qescape\""), None);
        assert_eq!(parse_string_literal("\"unclosed"), None);
        assert_eq!(parse_string_literal("123"), None);
        assert_eq!(parse_string_literal("b\"bytes\""), None);
        assert_eq!(parse_string_literal("'c'"), None);

        assert!(is_valid_rust_ident("on_saved"));
        assert!(is_valid_rust_ident("_internal_2"));
        assert!(is_valid_rust_ident("r#type"));
        assert!(is_valid_rust_ident("r#match"));
        assert!(is_valid_rust_ident("r#fn"));
        assert!(is_valid_rust_ident("r#async"));
        assert!(!is_valid_rust_ident(""));
        assert!(!is_valid_rust_ident("_"));
        assert!(!is_valid_rust_ident("r#_"));
        assert!(!is_valid_rust_ident("r#self"));
        assert!(!is_valid_rust_ident("r#Self"));
        assert!(!is_valid_rust_ident("r#super"));
        assert!(!is_valid_rust_ident("r#crate"));
        assert!(!is_valid_rust_ident("match"));
        assert!(!is_valid_rust_ident("type"));
        assert!(!is_valid_rust_ident("fn"));
        assert!(!is_valid_rust_ident("async"));
        assert!(!is_valid_rust_ident("2fast"));
        assert!(!is_valid_rust_ident("with-dash"));
        assert!(!is_valid_rust_ident("with space"));
    }

    #[test]
    fn duplicate_helpers_across_separate_attribute_groups_are_rejected() {
        let group_a = draki_parens(vec![ident("set")]);
        let group_b = draki_parens(vec![ident("set")]);
        let set_a = extract_draki_items(AttrScope::Model, &group_a).unwrap();
        let set_b = extract_draki_items(AttrScope::Model, &group_b).unwrap();
        let mut combined = set_a;
        combined.extend(set_b);
        let err = validate_model_items(&combined).expect_err("duplicate set across attributes");
        assert_eq!(
            err,
            "duplicate `set` in #[draki(...)] attribute on #[draki_model]"
        );

        let then_group_a = draki_parens(vec![ident("then"), punct('='), lit("\"on_saved\"")]);
        let then_group_b = draki_parens(vec![ident("then"), punct('='), lit("\"on_other\"")]);
        let then_a = extract_draki_items(AttrScope::Actions, &then_group_a).unwrap();
        let then_b = extract_draki_items(AttrScope::Actions, &then_group_b).unwrap();
        let mut thens = then_a;
        thens.extend(then_b);
        let then_err =
            validate_actions_items(&thens).expect_err("duplicate then across attributes");
        assert_eq!(
            then_err,
            "duplicate `then` in #[draki(...)] attribute on #[draki_actions]"
        );
    }

    #[test]
    fn validate_scoped_item_handles_raw_idents_interleaved_docs_generics_and_rejects_bad_targets() {
        // 1. Valid #[draki_model] with raw identifier struct/fields (`r#struct`, `r#type`, `r#match`)
        //    and multi-parameter generic field types containing commas and `->`.
        let mut valid_fields = Vec::new();
        valid_fields.extend(s_draki_attr(vec![s_ident("set")]));
        valid_fields.extend(s_outer_attr(vec![
            s_ident("doc"),
            s_punct('='),
            s_lit("\"doc\""),
        ]));
        valid_fields.extend([
            s_ident("pub"),
            s_ident("r#type"),
            s_punct(':'),
            s_ident("BTreeMap"),
            s_punct('<'),
            s_ident("String"),
            s_punct(','),
            s_ident("Box"),
            s_punct('<'),
            s_ident("dyn"),
            s_ident("Fn"),
            s_group('(', vec![]),
            s_punct_joint('-'),
            s_punct('>'),
            s_ident("Result"),
            s_punct('<'),
            s_ident("i32"),
            s_punct(','),
            s_ident("String"),
            s_punct_joint('>'),
            s_punct('>'),
            s_punct('>'),
            s_punct(','),
        ]);
        valid_fields.extend(s_draki_attr(vec![s_ident("toggle")]));
        valid_fields.extend([
            s_ident("pub"),
            s_ident("r#match"),
            s_punct(':'),
            s_ident("bool"),
        ]);

        let valid_model = vec![
            s_ident("pub"),
            s_ident("struct"),
            s_ident("r#struct"),
            s_group('{', valid_fields),
        ];
        assert_eq!(
            check_item(AttrScope::Model, valid_model),
            Vec::<String>::new()
        );

        // 2. Interleaved `///` doc (`#[doc = "..."]`) between two `#[draki(set)]` on the same field
        //    MUST still detect duplicate `set`.
        let mut interleaved_dup_fields = Vec::new();
        interleaved_dup_fields.extend(s_draki_attr(vec![s_ident("set")]));
        interleaved_dup_fields.extend(s_outer_attr(vec![
            s_ident("doc"),
            s_punct('='),
            s_lit("\"interleaved\""),
        ]));
        interleaved_dup_fields.extend(s_draki_attr(vec![s_ident("set")]));
        interleaved_dup_fields.extend([
            s_ident("pub"),
            s_ident("query"),
            s_punct(':'),
            s_ident("String"),
        ]);
        let interleaved_errs = check_item(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("struct"),
                s_ident("S"),
                s_group('{', interleaved_dup_fields),
            ],
        );
        assert_eq!(
            interleaved_errs,
            vec!["duplicate `set` in #[draki(...)] attribute on #[draki_model]"]
        );

        // 3. Dangling trailing `#[draki(set)]` inside struct body with no following field is rejected.
        let dangling_errs = check_item(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("struct"),
                s_ident("S"),
                s_group('{', s_draki_attr(vec![s_ident("set")])),
            ],
        );
        assert_eq!(
            dangling_errs,
            vec!["dangling #[draki(...)] attribute on #[draki_model] with no following field"]
        );

        // 4. Tuple struct, unit struct, and wrong item kind on #[draki_model] produce clear diagnostics.
        let tuple_errs = check_item(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("struct"),
                s_ident("Tup"),
                s_group('(', vec![s_ident("i32")]),
                s_punct(';'),
            ],
        );
        assert_eq!(
            tuple_errs,
            vec![
                "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a tuple struct"
            ]
        );

        let unit_errs = check_item(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("struct"),
                s_ident("Unit"),
                s_punct(';'),
            ],
        );
        assert_eq!(
            unit_errs,
            vec![
                "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a unit struct"
            ]
        );

        let wrong_model_errs = check_item(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("enum"),
                s_ident("E"),
                s_group('{', vec![s_ident("A")]),
            ],
        );
        assert_eq!(
            wrong_model_errs,
            vec!["#[draki_model] can only be applied to a named-field `struct`, found `enum`"]
        );

        // 5. #[draki_enum] rejects tuple/struct payload variants while allowing raw-ident unit variants.
        let valid_enum = check_item(
            AttrScope::Enum,
            vec![
                s_ident("pub"),
                s_ident("enum"),
                s_ident("r#type"),
                s_group(
                    '{',
                    vec![
                        s_ident("r#Match"),
                        s_punct(','),
                        s_ident("r#Fn"),
                        s_punct('='),
                        s_lit("1"),
                    ],
                ),
            ],
        );
        assert!(valid_enum.is_empty());

        let payload_enum_errs = check_item(
            AttrScope::Enum,
            vec![
                s_ident("pub"),
                s_ident("enum"),
                s_ident("Bad"),
                s_group(
                    '{',
                    vec![
                        s_ident("r#Type"),
                        s_group('(', vec![s_ident("String")]),
                        s_punct(','),
                    ],
                ),
            ],
        );
        assert_eq!(
            payload_enum_errs,
            vec![
                "#[draki_enum] only supports unit enum variants; variant `Type` cannot carry a tuple payload"
            ]
        );

        // 6. #[draki_actions] rejects trait impls, `async fn` with #[draki(...)], non-fn items with #[draki(...)],
        //    and dangling trailing #[draki(...)].
        let trait_impl_errs = check_item(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("MyTrait"),
                s_ident("for"),
                s_ident("State"),
                s_group('{', vec![]),
            ],
        );
        assert_eq!(
            trait_impl_errs,
            vec![
                "#[draki_actions] can only be applied to an inherent `impl` block, not a trait implementation (`impl Trait for Type`)"
            ]
        );

        let mut async_method_body = s_draki_attr(vec![s_ident("on_mount")]);
        async_method_body.extend([
            s_ident("pub"),
            s_ident("async"),
            s_ident("fn"),
            s_ident("load"),
            s_group('(', vec![]),
            s_group('{', vec![]),
        ]);
        let async_errs = check_item(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("State"),
                s_group('{', async_method_body),
            ],
        );
        assert_eq!(async_errs.len(), 1);
        assert!(async_errs[0].contains("`async fn` in #[draki_actions]"));

        let mut const_with_draki = s_draki_attr(vec![s_ident("on_mount")]);
        const_with_draki.extend([
            s_ident("const"),
            s_ident("LIMIT"),
            s_punct(':'),
            s_ident("usize"),
            s_punct('='),
            s_lit("1"),
            s_punct(';'),
        ]);
        let const_errs = check_item(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("State"),
                s_group('{', const_with_draki),
            ],
        );
        assert_eq!(
            const_errs,
            vec![
                "#[draki(...)] helper attributes on #[draki_actions] can only be placed on `fn` methods"
            ]
        );
    }
}
