//! Zero-dependency marker proc-macros for Draki Rust-owned ViewModels & Actions.
//!
//! - `#[draki_model]` validates and strips `#[draki(...)]` field attributes (`set`, `toggle`)
//!   after `draki build` reads them to generate typed `.draki/*.gen.ts` bindings and Rust `Message`/`update()`.
//! - `#[draki_actions]` validates and strips `#[draki(...)]` method attributes
//!   (`on_mount`, `then = "<ident>"`, `on_plugin_event = "<plugin>:<kind>"`).
//! - `#[draki_enum]` marks a Rust enum for TS union export and `AsRef<str>` generation, rejecting
//!   unsupported `#[draki(...)]` helper attributes.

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

fn collect_attr_tokens(stream: TokenStream) -> Vec<AttrToken> {
    stream
        .into_iter()
        .map(|tt| match tt {
            TokenTree::Ident(id) => AttrToken::Ident(id.to_string()),
            TokenTree::Punct(p) => AttrToken::Punct {
                ch: p.as_char(),
                joint: p.spacing() == Spacing::Joint,
            },
            TokenTree::Literal(lit) => AttrToken::Literal(lit.to_string()),
            TokenTree::Group(g) => {
                let delimiter = match g.delimiter() {
                    Delimiter::Parenthesis => '(',
                    Delimiter::Bracket => '[',
                    Delimiter::Brace => '{',
                    Delimiter::None => ' ',
                };
                AttrToken::Group {
                    delimiter,
                    tokens: collect_attr_tokens(g.stream()),
                }
            }
        })
        .collect()
}

fn parse_string_literal(raw: &str) -> Option<String> {
    if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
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

fn is_valid_rust_ident(name: &str) -> bool {
    if name.is_empty() || name == "_" {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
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
            [AttrToken::Ident(name)] if name == "set" => {
                if saw_set {
                    return Err(
                        "duplicate `set` in #[draki(...)] attribute on #[draki_model]".to_string(),
                    );
                }
                saw_set = true;
            }
            [AttrToken::Ident(name)] if name == "toggle" => {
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
            [AttrToken::Ident(name)] if name == "on_mount" => {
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
            ] if name == "on_plugin_event" => {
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
            ] if name == "then" => {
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
                if !is_valid_rust_ident(&target) {
                    return Err(format!(
                        "invalid #[draki(then = \"{target}\")] attribute on #[draki_actions]; `{target}` is not a valid Rust identifier"
                    ));
                }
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

fn draki_attr_group(tokens: &[TokenTree], idx: usize) -> Option<&Group> {
    if idx + 1 >= tokens.len() {
        return None;
    }
    let TokenTree::Punct(p) = &tokens[idx] else {
        return None;
    };
    if p.as_char() != '#' {
        return None;
    }
    let TokenTree::Group(g) = &tokens[idx + 1] else {
        return None;
    };
    if g.delimiter() != Delimiter::Bracket {
        return None;
    }
    match g.stream().into_iter().next() {
        Some(TokenTree::Ident(id)) if id.to_string() == "draki" => Some(g),
        _ => None,
    }
}

struct PendingDraki {
    tokens: Vec<AttrToken>,
    span: Span,
}

fn is_item_keyword(name: &str) -> bool {
    matches!(
        name,
        "struct"
            | "enum"
            | "impl"
            | "union"
            | "trait"
            | "fn"
            | "type"
            | "const"
            | "static"
            | "mod"
            | "use"
    )
}

fn validate_pending_group(
    scope: AttrScope,
    pending: &[PendingDraki],
    errors: &mut Vec<(String, Span)>,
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

fn process_draki_tokens(
    scope: AttrScope,
    tokens: &[TokenTree],
    errors: &mut Vec<(String, Span)>,
    reject_header_draki: bool,
) -> Vec<TokenTree> {
    let mut out: Vec<TokenTree> = Vec::with_capacity(tokens.len());
    let mut pending: Vec<PendingDraki> = Vec::new();
    let mut header_phase = reject_header_draki;
    let mut i = 0;

    while i < tokens.len() {
        if let Some(bracket_group) = draki_attr_group(tokens, i) {
            pending.push(PendingDraki {
                tokens: collect_attr_tokens(bracket_group.stream()),
                span: bracket_group.span(),
            });
            i += 2;
            continue;
        }

        let starts_item =
            matches!(&tokens[i], TokenTree::Ident(id) if is_item_keyword(&id.to_string()));
        if header_phase && starts_item {
            for attr in pending.drain(..) {
                errors.push((
                    format!(
                        "misplaced #[draki(...)] on the {} header; place helper attributes on fields or methods instead",
                        scope.macro_name()
                    ),
                    attr.span,
                ));
            }
            header_phase = false;
        } else if !header_phase && !pending.is_empty() {
            validate_pending_group(scope, &pending, errors);
            pending.clear();
        }

        match &tokens[i] {
            TokenTree::Group(group) => {
                let inner_tokens: Vec<TokenTree> = group.stream().into_iter().collect();
                let inner = process_draki_tokens(scope, &inner_tokens, errors, false);
                let mut rebuilt = Group::new(group.delimiter(), inner.into_iter().collect());
                rebuilt.set_span(group.span());
                out.push(TokenTree::Group(rebuilt));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }

    if header_phase {
        for attr in pending {
            errors.push((
                format!(
                    "misplaced #[draki(...)] on the {} header; place helper attributes on fields or methods instead",
                    scope.macro_name()
                ),
                attr.span,
            ));
        }
    } else if !pending.is_empty() {
        validate_pending_group(scope, &pending, errors);
    }

    out
}

/// Validates and strips `#[draki(...)]` helper attributes recursively from a token stream.
fn validate_and_strip_draki_attrs(
    scope: AttrScope,
    stream: TokenStream,
    errors: &mut Vec<(String, Span)>,
) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    process_draki_tokens(scope, &tokens, errors, true)
        .into_iter()
        .collect()
}

fn expand_marker_macro(scope: AttrScope, attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut errors: Vec<(String, Span)> = Vec::new();
    if let Some(first) = attr.into_iter().next() {
        errors.push((
            format!("{} does not accept attribute arguments", scope.macro_name()),
            first.span(),
        ));
    }

    let stripped = validate_and_strip_draki_attrs(scope, item, &mut errors);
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
#[proc_macro_attribute]
pub fn draki_model(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_marker_macro(AttrScope::Model, attr, item)
}

/// Marks an `impl` block whose `pub fn` methods are exported as typed Draki getters or actions.
#[proc_macro_attribute]
pub fn draki_actions(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand_marker_macro(AttrScope::Actions, attr, item)
}

/// Marks a Rust enum for TypeScript string-union export and `AsRef<str>` codegen (`data-[key=val]`).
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
                &draki_parens(vec![ident("set"), punct(','), ident("toggle")]),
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
    fn draki_actions_accepts_on_mount_and_then_ident_and_rejects_invalid_values() {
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
    fn string_literal_and_rust_ident_helpers_handle_boundaries() {
        assert_eq!(
            parse_string_literal("\"on_saved\"").as_deref(),
            Some("on_saved")
        );
        assert_eq!(
            parse_string_literal(r#""a\"b\\c\n\r\t\0\'""#).as_deref(),
            Some("a\"b\\c\n\r\t\0'")
        );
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
        assert!(!is_valid_rust_ident(""));
        assert!(!is_valid_rust_ident("_"));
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
}
