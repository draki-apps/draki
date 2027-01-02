use crate::attr::{
    ParsedActionMethodAttrs, ParsedAttr, PendingDraki, match_attr_at, reject_nested_draki_attrs,
    validate_pending_actions_attrs, validate_pending_model_attrs,
};
use crate::tokens::{
    AttrScope, Diagnostic, SpanRange, SpannedToken, SpannedTokenKind, format_type_tokens,
    is_bool_type_tokens, is_disallowed_plugin_event_param_type, is_single_colon_at, non_raw_ident,
    strip_raw_ident, unwrap_paren_type_tokens, update_angle_depth,
};

pub(crate) fn skip_visibility<S: Copy>(
    tokens: &[SpannedToken<S>],
    mut idx: usize,
    misplaced_msg: &str,
    errors: &mut Vec<Diagnostic<S>>,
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

/// Distinguishes higher-ranked lifetime binders `for<'a>` (`impl dyn for<'a> Trait<'a>`)
/// from trait implementation `for` (`impl Trait for Type`, including `impl Trait for <T as P>::Assoc`).
fn is_hrtb_for<S: Copy>(tokens: &[SpannedToken<S>], for_idx: usize) -> bool {
    let Some(SpannedToken {
        kind: SpannedTokenKind::Punct { ch: '<', .. },
        ..
    }) = tokens.get(for_idx + 1)
    else {
        return false;
    };
    matches!(
        tokens.get(for_idx + 2),
        Some(SpannedToken {
            kind: SpannedTokenKind::Punct {
                ch: '\'' | '>' | '#',
                ..
            },
            ..
        })
    )
}

fn strip_leading_attrs_on_param<S: Copy>(mut tokens: &[SpannedToken<S>]) -> &[SpannedToken<S>] {
    while let Some((_, consumed)) = match_attr_at(tokens, 0) {
        tokens = tokens.get(consumed..).unwrap_or(&[]);
    }
    tokens
}

fn is_mut_ref_prefix<S: Copy>(tokens: &[SpannedToken<S>]) -> Option<&[SpannedToken<S>]> {
    let tokens = unwrap_paren_type_tokens(tokens);
    let Some(SpannedToken {
        kind: SpannedTokenKind::Punct { ch: '&', .. },
        ..
    }) = tokens.first()
    else {
        return None;
    };
    let after_amp = tokens.get(1..).unwrap_or(&[]);
    // `&mut ...`
    if after_amp.first().and_then(non_raw_ident) == Some("mut") {
        return after_amp.get(1..);
    }
    // `&'a mut ...`
    if matches!(
        after_amp.first(),
        Some(SpannedToken {
            kind: SpannedTokenKind::Punct { ch: '\'', .. },
            ..
        })
    ) && matches!(
        after_amp.get(1),
        Some(SpannedToken {
            kind: SpannedTokenKind::Ident(_),
            ..
        })
    ) && after_amp.get(2).and_then(non_raw_ident) == Some("mut")
    {
        return after_amp.get(3..);
    }
    None
}

fn is_mut_self_receiver<S: Copy>(param: &[SpannedToken<S>]) -> bool {
    // Shorthand `&mut self` or `&'a mut self`
    if let Some(rest) = is_mut_ref_prefix(param) {
        return rest.len() == 1 && non_raw_ident(&rest[0]) == Some("self");
    }
    // Typed `[mut] self: &['a] mut Self`
    let after_mut = if param.first().and_then(non_raw_ident) == Some("mut") {
        param.get(1..).unwrap_or(&[])
    } else {
        param
    };
    if after_mut.first().and_then(non_raw_ident) == Some("self") && is_single_colon_at(after_mut, 1)
    {
        let ty = after_mut.get(2..).unwrap_or(&[]);
        if let Some(target_ty) = is_mut_ref_prefix(ty) {
            return !target_ty.is_empty();
        }
    }
    false
}

fn split_fn_params<S: Copy>(tokens: &[SpannedToken<S>]) -> Vec<&[SpannedToken<S>]> {
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut params = Vec::new();
    let mut angle_depth = 0usize;
    let mut start = 0usize;
    for (idx, tok) in tokens.iter().enumerate() {
        update_angle_depth(tokens, idx, &mut angle_depth);
        if angle_depth == 0 && matches!(tok.kind, SpannedTokenKind::Punct { ch: ',', .. }) {
            let slice = &tokens[start..idx];
            if !slice.is_empty() {
                params.push(slice);
            }
            start = idx + 1;
        }
    }
    if start < tokens.len() {
        params.push(&tokens[start..]);
    }
    params
}

fn validate_annotated_fn_signature<S: Copy>(
    body: &[SpannedToken<S>],
    after_fn_idx: usize,
    parsed: &ParsedActionMethodAttrs<S>,
    errors: &mut Vec<Diagnostic<S>>,
) {
    let Some(SpannedToken {
        kind: SpannedTokenKind::Ident(raw_fn_name),
        ..
    }) = body.get(after_fn_idx)
    else {
        return;
    };
    let clean_fn_name = strip_raw_ident(raw_fn_name).0;

    if let Some((ref target, target_span)) = parsed.then_target
        && strip_raw_ident(target).0 == clean_fn_name
    {
        errors.push((
            format!(
                "invalid #[draki(then = \"{target}\")] on #[draki_actions]; method `{clean_fn_name}` cannot reference itself as its own `then` callback"
            ),
            target_span,
        ));
    }

    let mut sig_idx = after_fn_idx + 1;
    if matches!(
        body.get(sig_idx),
        Some(SpannedToken {
            kind: SpannedTokenKind::Punct { ch: '<', .. },
            ..
        })
    ) {
        let mut gen_angle = 0usize;
        while sig_idx < body.len() {
            update_angle_depth(body, sig_idx, &mut gen_angle);
            sig_idx += 1;
            if gen_angle == 0 {
                break;
            }
        }
    }

    let Some(SpannedToken {
        kind:
            SpannedTokenKind::Group {
                delimiter: '(',
                tokens: param_tokens,
            },
        span: parens_span,
    }) = body.get(sig_idx)
    else {
        return;
    };

    let params = split_fn_params(param_tokens);
    let Some(first_raw_param) = params.first() else {
        errors.push((
            format!(
                "#[draki(...)] method `{clean_fn_name}` on #[draki_actions] must take `&mut self`"
            ),
            SpanRange::single(*parens_span),
        ));
        return;
    };

    let first_param = strip_leading_attrs_on_param(first_raw_param);
    if !is_mut_self_receiver(first_param) {
        errors.push((
            format!(
                "#[draki(...)] method `{clean_fn_name}` on #[draki_actions] must take `&mut self`"
            ),
            SpanRange::from_slice(first_raw_param, *parens_span),
        ));
        return;
    }

    let value_params = params.get(1..).unwrap_or(&[]);

    if parsed.saw_on_mount && !value_params.is_empty() {
        let start = value_params[0].first().map_or(*parens_span, |t| t.span);
        let end = value_params
            .last()
            .and_then(|s| s.last())
            .map_or(*parens_span, |t| t.span);
        errors.push((
            format!(
                "#[draki(on_mount)] method `{clean_fn_name}` on #[draki_actions] cannot accept parameters beyond `&mut self`"
            ),
            SpanRange::new(start, end),
        ));
    }

    if let Some((ref spec, _)) = parsed.on_plugin_event {
        if value_params.len() > 1 {
            let start = value_params[1].first().map_or(*parens_span, |t| t.span);
            let end = value_params
                .last()
                .and_then(|s| s.last())
                .map_or(*parens_span, |t| t.span);
            errors.push((
                format!(
                    "#[draki(on_plugin_event = \"{spec}\")] method `{clean_fn_name}` on #[draki_actions] accepts at most one `String` parameter beyond `&mut self`"
                ),
                SpanRange::new(start, end),
            ));
        } else if value_params.len() == 1 {
            let p1 = strip_leading_attrs_on_param(value_params[0]);
            if let Some(colon_pos) = (0..p1.len()).find(|&k| is_single_colon_at(p1, k)) {
                let param_ty = p1.get(colon_pos + 1..).unwrap_or(&[]);
                if !param_ty.is_empty() && is_disallowed_plugin_event_param_type(param_ty) {
                    let ty_str = format_type_tokens(param_ty);
                    errors.push((
                        format!(
                            "invalid parameter type `{ty_str}` on #[draki(on_plugin_event = \"{spec}\")] method `{clean_fn_name}` in #[draki_actions]; expected `String`"
                        ),
                        SpanRange::from_slice(param_ty, *parens_span),
                    ));
                }
            }
        }
    }
}

pub(crate) fn validate_model_fields<S: Copy>(
    fields: &[SpannedToken<S>],
    errors: &mut Vec<Diagnostic<S>>,
) {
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
                        tokens: bracket_tokens.to_vec(),
                        span,
                    });
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        "inner #![draki(...)] attributes are not supported on #[draki_model]"
                            .to_string(),
                        SpanRange::single(span),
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
                    SpanRange::single(pending[0].span),
                ));
            }
            break;
        }

        if matches!(fields[i].kind, SpannedTokenKind::Punct { ch: ',', .. }) {
            if !pending.is_empty() {
                errors.push((
                    "dangling #[draki(...)] attribute on #[draki_model] with no following field"
                        .to_string(),
                    SpanRange::single(pending[0].span),
                ));
                pending.clear();
            }
            i += 1;
            continue;
        }

        let parsed = validate_pending_model_attrs(&pending, errors);
        pending.clear();

        let field_start = i;
        let mut angle_depth = 0usize;
        let mut seen_colon = false;
        let mut type_tokens: Vec<SpannedToken<S>> = Vec::new();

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
                        errors.push((misplaced_in_type.to_string(), SpanRange::single(span)));
                    }
                    ParsedAttr::OuterOther { bracket_tokens }
                    | ParsedAttr::InnerOther { bracket_tokens } => {
                        reject_nested_draki_attrs(bracket_tokens, misplaced_in_type, errors);
                    }
                }
                i += consumed;
                continue;
            }
            if !seen_colon && is_single_colon_at(fields, i) {
                seen_colon = true;
                i += 1;
                continue;
            }
            if seen_colon {
                update_angle_depth(fields, i, &mut angle_depth);
                type_tokens.push(fields[i].clone());
            }
            if let SpannedTokenKind::Group { tokens: inner, .. } = &fields[i].kind {
                reject_nested_draki_attrs(inner, misplaced_in_type, errors);
            }
            i += 1;
        }

        if parsed.has_any {
            let fallback = parsed.first_attr_span.unwrap_or(fields[field_start].span);
            if !seen_colon || type_tokens.is_empty() {
                let end_idx = i.min(fields.len());
                let field_slice = fields.get(field_start..end_idx).unwrap_or(&[]);
                errors.push((
                    "#[draki(...)] field on #[draki_model] expected a `name: Type` declaration"
                        .to_string(),
                    SpanRange::from_slice(field_slice, fallback),
                ));
            } else if parsed.saw_toggle && !is_bool_type_tokens(&type_tokens) {
                let ty_str = format_type_tokens(&type_tokens);
                errors.push((
                    format!(
                        "invalid #[draki(toggle)] field type `{ty_str}` on #[draki_model]; #[draki(toggle)] requires a `bool` field"
                    ),
                    SpanRange::from_slice(&type_tokens, fallback),
                ));
            }
        }
    }
}

pub(crate) fn validate_enum_variants<S: Copy>(
    variants: &[SpannedToken<S>],
    errors: &mut Vec<Diagnostic<S>>,
) {
    let unsupported_msg =
        "#[draki(...)] helper attributes are not supported on #[draki_enum] items";
    let mut i = 0usize;

    while i < variants.len() {
        while let Some((attr, consumed)) = match_attr_at(variants, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } | ParsedAttr::InnerDraki { span } => {
                    errors.push((unsupported_msg.to_string(), SpanRange::single(span)));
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

        i = skip_visibility(variants, i, unsupported_msg, errors);
        if i >= variants.len() {
            break;
        }

        let variant_name = match &variants[i].kind {
            SpannedTokenKind::Ident(id) => Some(id.clone()),
            _ => None,
        };
        if variant_name.is_some() {
            i += 1;
        }

        if let Some(raw_variant_name) = variant_name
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
                SpanRange::single(*payload_span),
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
                        errors.push((unsupported_msg.to_string(), SpanRange::single(span)));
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

pub(crate) fn validate_actions_body<S: Copy>(
    body: &[SpannedToken<S>],
    errors: &mut Vec<Diagnostic<S>>,
) {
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
                        tokens: bracket_tokens.to_vec(),
                        span,
                    });
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        "inner #![draki(...)] attributes are not supported on #[draki_actions]"
                            .to_string(),
                        SpanRange::single(span),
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
                    SpanRange::single(pending[0].span),
                ));
            }
            break;
        }

        if matches!(body[i].kind, SpannedTokenKind::Punct { ch: ';', .. }) {
            if !pending.is_empty() {
                errors.push((
                    "dangling #[draki(...)] attribute on #[draki_actions] with no following method"
                        .to_string(),
                    SpanRange::single(pending[0].span),
                ));
                pending.clear();
            }
            i += 1;
            continue;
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
            let parsed = validate_pending_actions_attrs(&pending, errors);
            if !pending.is_empty() {
                if saw_async {
                    errors.push((
                        "invalid #[draki(...)] on `async fn` in #[draki_actions]; async methods borrow `self` across `.await` — return `impl Future<Output = ...> + Send + 'static` from a synchronous `fn` with `#[draki(then = \"...\")]` instead".to_string(),
                        SpanRange::single(pending[0].span),
                    ));
                } else {
                    validate_annotated_fn_signature(body, cursor + 1, &parsed, errors);
                }
            }
            pending.clear();
            i = cursor + 1;
        } else {
            if !pending.is_empty() {
                errors.push((
                    "#[draki(...)] helper attributes on #[draki_actions] can only be placed on `fn` methods"
                        .to_string(),
                    SpanRange::single(pending[0].span),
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
                        errors.push((misplaced_nested.to_string(), SpanRange::single(span)));
                    }
                    ParsedAttr::OuterOther { bracket_tokens }
                    | ParsedAttr::InnerOther { bracket_tokens } => {
                        reject_nested_draki_attrs(bracket_tokens, misplaced_nested, errors);
                    }
                }
                i += consumed;
                continue;
            }
            if is_fn {
                update_angle_depth(body, i, &mut angle_depth);
            }
            match &body[i].kind {
                // Any top-level `;` inside `impl { ... }` unconditionally terminates the item
                // (`fn ...;`, `const ... = 1 << 4;`, `type ...;`, `mac!(...);`).
                SpannedTokenKind::Punct { ch: ';', .. } => {
                    i += 1;
                    break;
                }
                SpannedTokenKind::Group {
                    delimiter: '{',
                    tokens: inner,
                } => {
                    reject_nested_draki_attrs(inner, misplaced_nested, errors);
                    let terminates_item = if is_fn {
                        angle_depth == 0
                    } else {
                        // Non-`fn` items in `impl` terminate at `{ ... }` only for braced macro calls (`mac! { ... }`).
                        i > 0 && matches!(body[i - 1].kind, SpannedTokenKind::Punct { ch: '!', .. })
                    };
                    if terminates_item {
                        i += 1;
                        break;
                    }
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

pub(crate) fn validate_scoped_item<S: Copy>(
    scope: AttrScope,
    tokens: &[SpannedToken<S>],
    fallback_span: S,
    errors: &mut Vec<Diagnostic<S>>,
) {
    let header_misplaced = format!(
        "misplaced #[draki(...)] on the {} header; place helper attributes on fields or methods instead",
        scope.macro_name()
    );

    if tokens.is_empty() {
        errors.push((
            format!("{} expected a Rust item", scope.macro_name()),
            SpanRange::single(fallback_span),
        ));
        return;
    }

    let mut i = 0usize;
    loop {
        while let Some((attr, consumed)) = match_attr_at(tokens, i) {
            match attr {
                ParsedAttr::OuterDraki { span, .. } => {
                    errors.push((header_misplaced.clone(), SpanRange::single(span)));
                }
                ParsedAttr::InnerDraki { span } => {
                    errors.push((
                        format!(
                            "inner #![draki(...)] attributes are not supported on {}",
                            scope.macro_name()
                        ),
                        SpanRange::single(span),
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
        let end_span = tokens.last().map_or(fallback_span, |t| t.span);
        errors.push((
            format!("{} expected a Rust item", scope.macro_name()),
            SpanRange::single(end_span),
        ));
        return;
    };
    let Some(item_kw) = non_raw_ident(kw_tok) else {
        errors.push((
            format!(
                "{} expected a valid Rust item declaration",
                scope.macro_name()
            ),
            SpanRange::single(kw_tok.span),
        ));
        reject_nested_draki_attrs(tokens.get(i..).unwrap_or(&[]), &header_misplaced, errors);
        return;
    };
    let kw_span = kw_tok.span;
    let after_kw = tokens.get(i + 1..).unwrap_or(&[]);

    match scope {
        AttrScope::Model => {
            if item_kw != "struct" {
                errors.push((
                    format!(
                        "#[draki_model] can only be applied to a named-field `struct`, found `{item_kw}`"
                    ),
                    SpanRange::single(kw_span),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
                return;
            }

            let mut tuple_span = None;
            let mut angle_depth = 0usize;
            for (h_idx, tok) in after_kw.iter().enumerate() {
                update_angle_depth(after_kw, h_idx, &mut angle_depth);
                if angle_depth == 0 {
                    if non_raw_ident(tok) == Some("where") {
                        break;
                    }
                    if matches!(tok.kind, SpannedTokenKind::Group { delimiter: '(', .. }) {
                        tuple_span = Some(tok.span);
                        break;
                    }
                }
            }

            if let Some(span) = tuple_span {
                errors.push((
                    "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a tuple struct".to_string(),
                    SpanRange::single(span),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
                return;
            }

            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: body_tokens,
                    },
                ..
            }) = after_kw.last()
            {
                let header_slice = after_kw
                    .get(..after_kw.len().saturating_sub(1))
                    .unwrap_or(&[]);
                reject_nested_draki_attrs(header_slice, &header_misplaced, errors);
                validate_model_fields(body_tokens, errors);
            } else {
                errors.push((
                    "#[draki_model] requires a struct with named fields (`struct Name { ... }`), not a unit struct".to_string(),
                    SpanRange::single(tokens.last().map_or(kw_span, |t| t.span)),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
            }
        }
        AttrScope::Enum => {
            if item_kw != "enum" {
                errors.push((
                    format!("#[draki_enum] can only be applied to an `enum`, found `{item_kw}`"),
                    SpanRange::single(kw_span),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
                return;
            }
            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: variant_tokens,
                    },
                ..
            }) = after_kw.last()
            {
                let header_slice = after_kw
                    .get(..after_kw.len().saturating_sub(1))
                    .unwrap_or(&[]);
                reject_nested_draki_attrs(header_slice, &header_misplaced, errors);
                validate_enum_variants(variant_tokens, errors);
            } else {
                errors.push((
                    "#[draki_enum] expected an `enum Name { ... }` body".to_string(),
                    SpanRange::single(tokens.last().map_or(kw_span, |t| t.span)),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
            }
        }
        AttrScope::Actions => {
            if item_kw != "impl" {
                errors.push((
                    format!(
                        "#[draki_actions] can only be applied to an inherent `impl` block, found `{item_kw}`"
                    ),
                    SpanRange::single(kw_span),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
                return;
            }
            if let Some(SpannedToken {
                kind:
                    SpannedTokenKind::Group {
                        delimiter: '{',
                        tokens: impl_body,
                    },
                ..
            }) = after_kw.last()
            {
                let header_slice = after_kw
                    .get(..after_kw.len().saturating_sub(1))
                    .unwrap_or(&[]);
                reject_nested_draki_attrs(header_slice, &header_misplaced, errors);

                let mut angle_depth = 0usize;
                let mut in_where = false;
                for (h_idx, tok) in header_slice.iter().enumerate() {
                    update_angle_depth(header_slice, h_idx, &mut angle_depth);
                    if angle_depth == 0 {
                        if non_raw_ident(tok) == Some("where") {
                            in_where = true;
                        } else if !in_where
                            && non_raw_ident(tok) == Some("for")
                            && !is_hrtb_for(header_slice, h_idx)
                        {
                            errors.push((
                                "#[draki_actions] can only be applied to an inherent `impl` block, not a trait implementation (`impl Trait for Type`)".to_string(),
                                SpanRange::single(tok.span),
                            ));
                            break;
                        }
                    }
                }

                validate_actions_body(impl_body, errors);
            } else {
                errors.push((
                    "#[draki_actions] expected an `impl Type { ... }` block".to_string(),
                    SpanRange::single(tokens.last().map_or(kw_span, |t| t.span)),
                ));
                reject_nested_draki_attrs(after_kw, &header_misplaced, errors);
            }
        }
    }
}
