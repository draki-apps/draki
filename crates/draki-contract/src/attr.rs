use crate::tokens::{
    AttrScope, Diagnostic, SpanRange, SpannedToken, SpannedTokenKind, format_spanned_tokens,
    parse_string_literal, strip_raw_ident, validate_then_ident,
};

pub(crate) struct PendingDraki<S: Copy> {
    pub(crate) tokens: Vec<SpannedToken<S>>,
    pub(crate) span: S,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ParsedModelFieldAttrs<S: Copy> {
    pub(crate) has_any: bool,
    pub(crate) saw_set: bool,
    pub(crate) saw_toggle: bool,
    pub(crate) first_attr_span: Option<S>,
}

impl<S: Copy> Default for ParsedModelFieldAttrs<S> {
    fn default() -> Self {
        Self {
            has_any: false,
            saw_set: false,
            saw_toggle: false,
            first_attr_span: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ParsedActionMethodAttrs<S: Copy> {
    pub(crate) saw_on_mount: bool,
    pub(crate) then_target: Option<(String, SpanRange<S>)>,
    pub(crate) on_plugin_event: Option<(String, SpanRange<S>)>,
}

impl<S: Copy> Default for ParsedActionMethodAttrs<S> {
    fn default() -> Self {
        Self {
            saw_on_mount: false,
            then_target: None,
            on_plugin_event: None,
        }
    }
}

pub(crate) enum ParsedAttr<'a, S: Copy> {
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

#[inline]
pub(crate) fn is_draki_bracket<S: Copy>(bracket_tokens: &[SpannedToken<S>]) -> bool {
    matches!(
        bracket_tokens.first(),
        Some(SpannedToken {
            kind: SpannedTokenKind::Ident(id),
            ..
        }) if strip_raw_ident(id).0 == "draki"
    )
}

pub(crate) fn match_attr_at<S: Copy>(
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

pub(crate) fn reject_nested_draki_attrs<S: Copy>(
    tokens: &[SpannedToken<S>],
    message: &str,
    errors: &mut Vec<Diagnostic<S>>,
) {
    let mut i = 0usize;
    while i < tokens.len() {
        if let Some((attr, consumed)) = match_attr_at(tokens, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                    errors.push((message.to_string(), SpanRange::single(span)));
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

pub(crate) fn validate_plugin_event_spec(spec: &str) -> Result<(), String> {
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

#[inline]
fn actions_attr_expected() -> &'static str {
    "expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
}

pub(crate) fn extract_spanned_draki_items<'a, S: Copy>(
    scope: AttrScope,
    bracket_tokens: &'a [SpannedToken<S>],
    bracket_span: S,
    errors: &mut Vec<Diagnostic<S>>,
) -> Vec<(&'a [SpannedToken<S>], S)> {
    let scope_name = scope.macro_name();
    let Some((draki_tok, rest)) = bracket_tokens.split_first() else {
        errors.push((
            format!(
                "invalid #[draki] attribute on {scope_name}: expected parenthesized arguments #[draki(...)]"
            ),
            SpanRange::single(bracket_span),
        ));
        return Vec::new();
    };
    let (inner, parens_span) = match rest {
        [
            SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '(',
                        tokens,
                    },
                span: group_span,
            },
        ] => (tokens.as_slice(), *group_span),
        [] => {
            errors.push((
                format!(
                    "invalid #[draki] attribute on {scope_name}: expected parenthesized arguments #[draki(...)]"
                ),
                SpanRange::single(draki_tok.span),
            ));
            return Vec::new();
        }
        _ => {
            errors.push((
                format!(
                    "invalid #[draki{}] attribute on {scope_name}: expected #[draki(...)]",
                    format_spanned_tokens(rest)
                ),
                SpanRange::from_slice(rest, bracket_span),
            ));
            return Vec::new();
        }
    };

    if inner.is_empty() {
        errors.push((
            format!("expected at least one argument inside #[draki(...)] on {scope_name}"),
            SpanRange::single(parens_span),
        ));
        return Vec::new();
    }

    let mut items = Vec::new();
    let mut start = 0usize;
    for (idx, tok) in inner.iter().enumerate() {
        if matches!(tok.kind, SpannedTokenKind::Punct { ch: ',', .. }) {
            let slice = &inner[start..idx];
            if slice.is_empty() {
                errors.push((
                    format!("unexpected empty item before `,` in #[draki(...)] on {scope_name}"),
                    SpanRange::single(tok.span),
                ));
            } else {
                items.push((slice, parens_span));
            }
            start = idx + 1;
        }
    }
    if start < inner.len() {
        items.push((&inner[start..], parens_span));
    }
    items
}

pub(crate) fn validate_pending_model_attrs<S: Copy>(
    pending: &[PendingDraki<S>],
    errors: &mut Vec<Diagnostic<S>>,
) -> ParsedModelFieldAttrs<S> {
    if pending.is_empty() {
        return ParsedModelFieldAttrs::default();
    }
    let mut out = ParsedModelFieldAttrs {
        has_any: true,
        saw_set: false,
        saw_toggle: false,
        first_attr_span: Some(pending[0].span),
    };
    let mut all_items = Vec::new();
    for attr in pending {
        all_items.extend(extract_spanned_draki_items(
            AttrScope::Model,
            &attr.tokens,
            attr.span,
            errors,
        ));
    }
    for (item, fallback_span) in all_items {
        let item_range = SpanRange::from_slice(item, fallback_span);
        match item {
            [
                SpannedToken {
                    kind: SpannedTokenKind::Ident(name),
                    ..
                },
            ] if strip_raw_ident(name).0 == "set" => {
                if out.saw_set {
                    errors.push((
                        "duplicate `set` in #[draki(...)] attribute on #[draki_model]".to_string(),
                        item_range,
                    ));
                }
                out.saw_set = true;
            }
            [
                SpannedToken {
                    kind: SpannedTokenKind::Ident(name),
                    ..
                },
            ] if strip_raw_ident(name).0 == "toggle" => {
                if out.saw_toggle {
                    errors.push((
                        "duplicate `toggle` in #[draki(...)] attribute on #[draki_model]"
                            .to_string(),
                        item_range,
                    ));
                }
                out.saw_toggle = true;
            }
            _ => {
                errors.push((
                    format!(
                        "invalid #[draki(...)] attribute `{}` on #[draki_model]; expected `set` or `toggle`",
                        format_spanned_tokens(item)
                    ),
                    item_range,
                ));
            }
        }
    }
    out
}

pub(crate) fn validate_pending_actions_attrs<S: Copy>(
    pending: &[PendingDraki<S>],
    errors: &mut Vec<Diagnostic<S>>,
) -> ParsedActionMethodAttrs<S> {
    if pending.is_empty() {
        return ParsedActionMethodAttrs::default();
    }
    let mut out = ParsedActionMethodAttrs::default();
    let mut saw_then = false;
    let mut saw_on_plugin_event = false;

    let mut all_items = Vec::new();
    for attr in pending {
        all_items.extend(extract_spanned_draki_items(
            AttrScope::Actions,
            &attr.tokens,
            attr.span,
            errors,
        ));
    }

    for (item, fallback_span) in all_items {
        let item_range = SpanRange::from_slice(item, fallback_span);
        match item {
            [
                SpannedToken {
                    kind: SpannedTokenKind::Ident(name),
                    ..
                },
            ] if strip_raw_ident(name).0 == "on_mount" => {
                if out.saw_on_mount {
                    errors.push((
                        "duplicate `on_mount` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                        item_range,
                    ));
                }
                out.saw_on_mount = true;
            }
            [
                SpannedToken {
                    kind: SpannedTokenKind::Ident(name),
                    ..
                },
                SpannedToken {
                    kind:
                        SpannedTokenKind::Punct {
                            ch: '=',
                            joint: false,
                        },
                    ..
                },
                lit_tok @ SpannedToken {
                    kind: SpannedTokenKind::Literal(raw_lit),
                    ..
                },
            ] if strip_raw_ident(name).0 == "on_plugin_event" => {
                if saw_on_plugin_event {
                    errors.push((
                        "duplicate `on_plugin_event` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                        item_range,
                    ));
                } else {
                    saw_on_plugin_event = true;
                    let lit_range = SpanRange::single(lit_tok.span);
                    let Some(spec) = parse_string_literal(raw_lit) else {
                        errors.push((
                            format!(
                                "invalid #[draki(on_plugin_event = {raw_lit})] attribute on #[draki_actions]; expected a string literal like `on_plugin_event = \"plugin:kind\"`"
                            ),
                            lit_range,
                        ));
                        continue;
                    };
                    match validate_plugin_event_spec(&spec) {
                        Ok(()) => {
                            out.on_plugin_event = Some((spec, lit_range));
                        }
                        Err(msg) => errors.push((msg, lit_range)),
                    }
                }
            }
            [
                SpannedToken {
                    kind: SpannedTokenKind::Ident(name),
                    ..
                },
                SpannedToken {
                    kind:
                        SpannedTokenKind::Punct {
                            ch: '=',
                            joint: false,
                        },
                    ..
                },
                lit_tok @ SpannedToken {
                    kind: SpannedTokenKind::Literal(raw_lit),
                    ..
                },
            ] if strip_raw_ident(name).0 == "then" => {
                if saw_then {
                    errors.push((
                        "duplicate `then` in #[draki(...)] attribute on #[draki_actions]"
                            .to_string(),
                        item_range,
                    ));
                } else {
                    saw_then = true;
                    let lit_range = SpanRange::single(lit_tok.span);
                    let Some(target) = parse_string_literal(raw_lit) else {
                        errors.push((
                            format!(
                                "invalid #[draki(then = {raw_lit})] attribute on #[draki_actions]; expected a string literal identifier like `then = \"on_done\"`"
                            ),
                            lit_range,
                        ));
                        continue;
                    };
                    match validate_then_ident(&target) {
                        Ok(()) => {
                            out.then_target = Some((target, lit_range));
                        }
                        Err(msg) => errors.push((msg, lit_range)),
                    }
                }
            }
            _ => {
                errors.push((
                    format!(
                        "invalid #[draki(...)] attribute `{}` on #[draki_actions]; {}",
                        format_spanned_tokens(item),
                        actions_attr_expected()
                    ),
                    item_range,
                ));
            }
        }
    }

    out
}

#[cfg(test)]
pub(crate) fn validate_draki_bracket_tokens<S: Copy>(
    scope: AttrScope,
    bracket_tokens: &[SpannedToken<S>],
    fallback_span: S,
) -> Result<(), Diagnostic<S>> {
    let mut errors = Vec::new();
    match scope {
        AttrScope::Enum => {
            errors.push((
                format!(
                    "#[draki(...)] helper attributes are not supported on {} items",
                    scope.macro_name()
                ),
                SpanRange::from_slice(bracket_tokens, fallback_span),
            ));
        }
        AttrScope::Model => {
            let pending = [PendingDraki {
                tokens: bracket_tokens.to_vec(),
                span: fallback_span,
            }];
            let _ = validate_pending_model_attrs(&pending, &mut errors);
        }
        AttrScope::Actions => {
            let pending = [PendingDraki {
                tokens: bracket_tokens.to_vec(),
                span: fallback_span,
            }];
            let _ = validate_pending_actions_attrs(&pending, &mut errors);
        }
    }
    match errors.into_iter().next() {
        Some(diag) => Err(diag),
        None => Ok(()),
    }
}
