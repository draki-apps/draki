//! Zero-dependency marker proc-macros for Draki Rust-owned ViewModels & Actions.
//!
//! - [`draki_model`] validates and strips `#[draki(...)]` field attributes (`set`, `toggle`)
//!   after `draki build` reads them to generate typed `.draki/*.gen.ts` bindings and Rust `Message`/`update()`.
//! - [`draki_actions`] validates and strips `#[draki(...)]` method attributes
//!   (`on_mount`, `then = "<ident>"`, `on_plugin_event = "<plugin>:<kind>"`).
//! - [`draki_enum`] marks a unit-variant Rust enum for TS union export and `AsRef<str>` generation,
//!   rejecting unsupported `#[draki(...)]` helper attributes and payload variants.

mod attr;
mod tokens;
mod validate;

use proc_macro::{Delimiter, Group, Ident, Literal, Punct, Spacing, Span, TokenStream, TokenTree};

use crate::tokens::{AttrScope, Diagnostic, SpanRange, collect_spanned_tokens, strip_raw_ident};
use crate::validate::validate_scoped_item;

/// Emits a fully qualified `::core::compile_error!("...");` spanning `range.start..=range.end`
/// so caller crates using `#![no_implicit_prelude]`, custom preludes, or local `compile_error`
/// macros never experience shadowing or unresolved-name errors, while `rustc` underlines the
/// full offending token range identically to `syn::Error::new_spanned`.
fn make_compile_error(message: &str, range: SpanRange<Span>) -> TokenStream {
    let mut lead_colon_a = Punct::new(':', Spacing::Joint);
    lead_colon_a.set_span(range.start);
    let mut lead_colon_b = Punct::new(':', Spacing::Alone);
    lead_colon_b.set_span(range.start);
    let mut core_ident = Ident::new("core", range.start);
    core_ident.set_span(range.start);
    let mut mid_colon_a = Punct::new(':', Spacing::Joint);
    mid_colon_a.set_span(range.start);
    let mut mid_colon_b = Punct::new(':', Spacing::Alone);
    mid_colon_b.set_span(range.start);
    let mut macro_ident = Ident::new("compile_error", range.start);
    macro_ident.set_span(range.start);
    let mut bang = Punct::new('!', Spacing::Alone);
    bang.set_span(range.start);

    let mut lit = Literal::string(message);
    lit.set_span(range.end);
    let mut group = Group::new(
        Delimiter::Parenthesis,
        TokenStream::from(TokenTree::Literal(lit)),
    );
    group.set_span(range.end);
    let mut semi = Punct::new(';', Spacing::Alone);
    semi.set_span(range.end);

    [
        TokenTree::Punct(lead_colon_a),
        TokenTree::Punct(lead_colon_b),
        TokenTree::Ident(core_ident),
        TokenTree::Punct(mid_colon_a),
        TokenTree::Punct(mid_colon_b),
        TokenTree::Ident(macro_ident),
        TokenTree::Punct(bang),
        TokenTree::Group(group),
        TokenTree::Punct(semi),
    ]
    .into_iter()
    .collect()
}

fn first_non_empty_ident_in_stream(stream: TokenStream) -> Option<String> {
    for tt in stream {
        match tt {
            TokenTree::Group(g) if g.delimiter() == Delimiter::None => {
                if let Some(id) = first_non_empty_ident_in_stream(g.stream()) {
                    return Some(id);
                }
            }
            TokenTree::Ident(id) => return Some(id.to_string()),
            _ => return None,
        }
    }
    None
}

fn is_raw_or_plain_draki_group(group: &Group) -> bool {
    if group.delimiter() != Delimiter::Bracket {
        return false;
    }
    first_non_empty_ident_in_stream(group.stream())
        .is_some_and(|id| strip_raw_ident(&id).0 == "draki")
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

/// Strips `#[draki(...)]` / `#[r#draki(...)]` attributes while cloning untouched `Group`s
/// verbatim so their original delimiter spans and `SyntaxContext` hygiene remain intact.
fn strip_draki_tokens(tokens: &[TokenTree]) -> (TokenStream, bool) {
    let mut out: Vec<TokenTree> = Vec::with_capacity(tokens.len());
    let mut changed = false;
    let mut i = 0usize;
    while i < tokens.len() {
        if let Some(consumed) = draki_attr_span_len(tokens, i) {
            changed = true;
            i += consumed;
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(group) => {
                let inner_vec: Vec<TokenTree> = group.stream().into_iter().collect();
                let (stripped_inner, inner_changed) = strip_draki_tokens(&inner_vec);
                if inner_changed {
                    changed = true;
                    let mut rebuilt = Group::new(group.delimiter(), stripped_inner);
                    rebuilt.set_span(group.span());
                    out.push(TokenTree::Group(rebuilt));
                } else {
                    out.push(TokenTree::Group(group.clone()));
                }
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }
    (out.into_iter().collect(), changed)
}

fn expand_marker_macro(scope: AttrScope, attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut errors: Vec<Diagnostic<Span>> = Vec::new();
    let attr_spanned = collect_spanned_tokens(attr);
    if !attr_spanned.is_empty() {
        errors.push((
            format!("{} does not accept attribute arguments", scope.macro_name()),
            SpanRange::from_slice(&attr_spanned, Span::call_site()),
        ));
    }

    let spanned = collect_spanned_tokens(item.clone());
    validate_scoped_item(scope, &spanned, Span::call_site(), &mut errors);

    let raw_tokens: Vec<TokenTree> = item.into_iter().collect();
    let (stripped, _) = strip_draki_tokens(&raw_tokens);
    if errors.is_empty() {
        return stripped;
    }

    let mut combined = TokenStream::new();
    for (msg, range) in errors {
        combined.extend(make_compile_error(&msg, range));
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
/// Tuple structs, unit structs, non-struct items, non-`bool` `#[draki(toggle)]` fields, and
/// duplicate `#[draki(...)]` helpers fail at compile time:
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
///
/// ```compile_fail
/// use draki_contract::draki_model;
///
/// #[draki_model]
/// pub struct BadToggleType {
///     #[draki(toggle)]
///     pub count: i32,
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
/// Bare Rust keywords in `then = "..."`, trait implementations, `#[draki(...)]` on `async fn`,
/// and `#[draki(...)]` on non-`&mut self` methods fail at compile time with actionable diagnostics:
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
///
/// ```compile_fail
/// use draki_contract::draki_actions;
///
/// pub struct S;
///
/// #[draki_actions]
/// impl S {
///     #[draki(on_mount)]
///     pub fn bad_getter(&self) -> i32 { 0 }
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
    use crate::attr::{
        PendingDraki, validate_draki_bracket_tokens, validate_pending_actions_attrs,
        validate_pending_model_attrs,
    };
    use crate::tokens::{
        AttrScope, Diagnostic, SpanRange, SpannedToken, SpannedTokenKind, is_bool_type_tokens,
        is_disallowed_plugin_event_param_type, parse_string_literal, validate_then_ident,
    };
    use crate::validate::validate_scoped_item;

    fn is_valid_rust_ident(name: &str) -> bool {
        validate_then_ident(name).is_ok()
    }

    fn s_ident_at(name: &str, span: usize) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Ident(name.to_string()),
            span,
        }
    }

    fn s_ident(name: &str) -> SpannedToken<usize> {
        s_ident_at(name, 0)
    }

    fn s_punct_at(ch: char, span: usize) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Punct { ch, joint: false },
            span,
        }
    }

    fn s_punct(ch: char) -> SpannedToken<usize> {
        s_punct_at(ch, 0)
    }

    fn s_punct_joint_at(ch: char, span: usize) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Punct { ch, joint: true },
            span,
        }
    }

    fn s_punct_joint(ch: char) -> SpannedToken<usize> {
        s_punct_joint_at(ch, 0)
    }

    fn s_lit_at(raw: &str, span: usize) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Literal(raw.to_string()),
            span,
        }
    }

    fn s_lit(raw: &str) -> SpannedToken<usize> {
        s_lit_at(raw, 0)
    }

    fn s_group_at(
        delimiter: char,
        tokens: Vec<SpannedToken<usize>>,
        span: usize,
    ) -> SpannedToken<usize> {
        SpannedToken {
            kind: SpannedTokenKind::Group { delimiter, tokens },
            span,
        }
    }

    fn s_group(delimiter: char, tokens: Vec<SpannedToken<usize>>) -> SpannedToken<usize> {
        s_group_at(delimiter, tokens, 0)
    }

    fn draki_parens(inner: Vec<SpannedToken<usize>>) -> Vec<SpannedToken<usize>> {
        vec![s_ident("draki"), s_group('(', inner)]
    }

    fn s_outer_attr(inner: Vec<SpannedToken<usize>>) -> Vec<SpannedToken<usize>> {
        vec![s_punct('#'), s_group('[', inner)]
    }

    fn s_draki_attr(args: Vec<SpannedToken<usize>>) -> Vec<SpannedToken<usize>> {
        s_outer_attr(vec![s_ident("draki"), s_group('(', args)])
    }

    fn check_bracket(scope: AttrScope, tokens: &[SpannedToken<usize>]) -> Result<(), String> {
        validate_draki_bracket_tokens(scope, tokens, 0).map_err(|(msg, _)| msg)
    }

    fn check_item(scope: AttrScope, tokens: Vec<SpannedToken<usize>>) -> Vec<String> {
        let mut errors = Vec::new();
        validate_scoped_item(scope, &tokens, 0, &mut errors);
        errors.into_iter().map(|(msg, _)| msg).collect()
    }

    fn check_item_diags(
        scope: AttrScope,
        tokens: Vec<SpannedToken<usize>>,
    ) -> Vec<Diagnostic<usize>> {
        let mut errors = Vec::new();
        validate_scoped_item(scope, &tokens, 999, &mut errors);
        errors
    }

    #[test]
    fn draki_model_accepts_set_toggle_and_rejects_typos_empty_or_duplicates() {
        assert!(check_bracket(AttrScope::Model, &draki_parens(vec![s_ident("set")])).is_ok());
        assert!(check_bracket(AttrScope::Model, &draki_parens(vec![s_ident("toggle")])).is_ok());
        assert!(
            check_bracket(
                AttrScope::Model,
                &draki_parens(vec![s_ident("r#set"), s_punct(','), s_ident("r#toggle")]),
            )
            .is_ok()
        );
        assert!(
            check_bracket(
                AttrScope::Model,
                &draki_parens(vec![s_ident("toggle"), s_punct(',')]),
            )
            .is_ok()
        );

        let typo = check_bracket(AttrScope::Model, &draki_parens(vec![s_ident("togle")]))
            .expect_err("typo `togle` must be rejected");
        assert_eq!(
            typo,
            "invalid #[draki(...)] attribute `togle` on #[draki_model]; expected `set` or `toggle`"
        );

        let empty = check_bracket(AttrScope::Model, &draki_parens(vec![]))
            .expect_err("empty #[draki()] must be rejected");
        assert_eq!(
            empty,
            "expected at least one argument inside #[draki(...)] on #[draki_model]"
        );

        let empty_comma = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![
                s_ident("set"),
                s_punct(','),
                s_punct(','),
                s_ident("toggle"),
            ]),
        )
        .expect_err("empty comma item must be rejected");
        assert_eq!(
            empty_comma,
            "unexpected empty item before `,` in #[draki(...)] on #[draki_model]"
        );

        let leading_comma = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![s_punct(','), s_ident("set")]),
        )
        .expect_err("leading comma must be rejected");
        assert!(leading_comma.contains("unexpected empty item before `,`"));

        let bare = check_bracket(AttrScope::Model, &[s_ident("draki")])
            .expect_err("bare #[draki] must be rejected");
        assert_eq!(
            bare,
            "invalid #[draki] attribute on #[draki_model]: expected parenthesized arguments #[draki(...)]"
        );

        let non_paren_eq = check_bracket(
            AttrScope::Model,
            &[s_ident("draki"), s_punct('='), s_lit("\"x\"")],
        )
        .expect_err("non-parenthesized #[draki = \"x\"] must be rejected");
        assert_eq!(
            non_paren_eq,
            "invalid #[draki= \"x\"] attribute on #[draki_model]: expected #[draki(...)]"
        );

        let non_paren_bracket = check_bracket(
            AttrScope::Model,
            &[s_ident("draki"), s_group('[', vec![s_ident("set")])],
        )
        .expect_err("bracketed #[draki[set]] must be rejected");
        assert_eq!(
            non_paren_bracket,
            "invalid #[draki[set]] attribute on #[draki_model]: expected #[draki(...)]"
        );

        let action_attr_on_model =
            check_bracket(AttrScope::Model, &draki_parens(vec![s_ident("on_mount")]))
                .expect_err("on_mount on model must be rejected");
        assert!(action_attr_on_model.contains("`on_mount` on #[draki_model]"));

        let kv_on_model = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![s_ident("set"), s_punct('='), s_ident("true")]),
        )
        .expect_err("key-value set = true must be rejected");
        assert!(kv_on_model.contains("`set = true` on #[draki_model]"));

        let dup_set = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![s_ident("set"), s_punct(','), s_ident("set")]),
        )
        .expect_err("duplicate set must be rejected");
        assert_eq!(
            dup_set,
            "duplicate `set` in #[draki(...)] attribute on #[draki_model]"
        );

        let dup_toggle = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![s_ident("toggle"), s_punct(','), s_ident("toggle")]),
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
            check_bracket(AttrScope::Actions, &draki_parens(vec![s_ident("on_mount")])).is_ok()
        );
        assert!(
            check_bracket(
                AttrScope::Actions,
                &draki_parens(vec![s_ident("then"), s_punct('='), s_lit("\"on_saved\"")]),
            )
            .is_ok()
        );
        assert!(
            check_bracket(
                AttrScope::Actions,
                &draki_parens(vec![
                    s_ident("on_mount"),
                    s_punct(','),
                    s_ident("then"),
                    s_punct('='),
                    s_lit("r#\"on_loaded_2\"#"),
                ]),
            )
            .is_ok()
        );

        for raw_target in ["\"r#type\"", "\"r#match\"", "\"r#fn\"", "\"r#async\""] {
            assert!(
                check_bracket(
                    AttrScope::Actions,
                    &draki_parens(vec![s_ident("then"), s_punct('='), s_lit(raw_target)]),
                )
                .is_ok(),
                "expected raw identifier {raw_target} to be accepted"
            );
        }

        let kw_err = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("then"), s_punct('='), s_lit("\"match\"")]),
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
            let err = check_bracket(
                AttrScope::Actions,
                &draki_parens(vec![s_ident("then"), s_punct('='), s_lit(forbidden_raw)]),
            )
            .expect_err("forbidden raw identifier must be rejected");
            assert!(err.contains("cannot be used as a raw identifier"), "{err}");
        }

        let numeric_then = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("then"), s_punct('='), s_lit("123")]),
        )
        .expect_err("numeric then = 123 must be rejected");
        assert_eq!(
            numeric_then,
            "invalid #[draki(then = 123)] attribute on #[draki_actions]; expected a string literal identifier like `then = \"on_done\"`"
        );

        let bad_ident_then = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("then"), s_punct('='), s_lit("\"123bad\"")]),
        )
        .expect_err("non-ident string must be rejected");
        assert_eq!(
            bad_ident_then,
            "invalid #[draki(then = \"123bad\")] attribute on #[draki_actions]; `123bad` is not a valid Rust identifier"
        );

        let empty_then = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("then"), s_punct('='), s_lit("\"\"")]),
        )
        .expect_err("empty then target must be rejected");
        assert!(empty_then.contains("not a valid Rust identifier"));

        let joint_eq = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("then"),
                s_punct_joint('='),
                s_punct('='),
                s_lit("\"on_saved\""),
            ]),
        )
        .expect_err("joint == must be rejected");
        assert_eq!(
            joint_eq,
            "invalid #[draki(...)] attribute `then == \"on_saved\"` on #[draki_actions]; expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
        );

        let ident_rhs = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("then"), s_punct('='), s_ident("on_saved")]),
        )
        .expect_err("unquoted ident rhs must be rejected");
        assert!(ident_rhs.contains(
            "expected `on_mount`, `then = \"<ident>\"`, or `on_plugin_event = \"<plugin>:<kind>\"`"
        ));

        let dup_on_mount = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![s_ident("on_mount"), s_punct(','), s_ident("on_mount")]),
        )
        .expect_err("duplicate on_mount must be rejected");
        assert_eq!(
            dup_on_mount,
            "duplicate `on_mount` in #[draki(...)] attribute on #[draki_actions]"
        );

        let dup_then = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("then"),
                s_punct('='),
                s_lit("\"a\""),
                s_punct(','),
                s_ident("then"),
                s_punct('='),
                s_lit("\"b\""),
            ]),
        )
        .expect_err("duplicate then must be rejected");
        assert_eq!(
            dup_then,
            "duplicate `then` in #[draki(...)] attribute on #[draki_actions]"
        );

        let model_attr_on_actions =
            check_bracket(AttrScope::Actions, &draki_parens(vec![s_ident("toggle")]))
                .expect_err("toggle on actions must be rejected");
        assert!(model_attr_on_actions.contains("`toggle` on #[draki_actions]"));
    }

    #[test]
    fn draki_actions_accepts_on_plugin_event_and_rejects_invalid_specs() {
        assert!(
            check_bracket(
                AttrScope::Actions,
                &draki_parens(vec![
                    s_ident("on_plugin_event"),
                    s_punct('='),
                    s_lit("\"spark-host:refresh-summon\""),
                ]),
            )
            .is_ok()
        );
        assert!(
            check_bracket(
                AttrScope::Actions,
                &draki_parens(vec![
                    s_ident("on_plugin_event"),
                    s_punct('='),
                    s_lit("\"spark-host:locale-changed\""),
                    s_punct(','),
                    s_ident("then"),
                    s_punct('='),
                    s_lit("\"on_locale\""),
                ]),
            )
            .is_ok()
        );

        let missing_colon = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"spark-host\""),
            ]),
        )
        .expect_err("missing colon must be rejected");
        assert!(missing_colon.contains("containing `:`"));

        let empty_plugin = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\":refresh\""),
            ]),
        )
        .expect_err("empty plugin must be rejected");
        assert!(empty_plugin.contains("plugin name must be non-empty"));

        let empty_kind = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"spark-host:\""),
            ]),
        )
        .expect_err("empty kind must be rejected");
        assert!(empty_kind.contains("event kind must be non-empty"));

        let whitespace_plugin = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\" spark-host:refresh\""),
            ]),
        )
        .expect_err("whitespace plugin must be rejected");
        assert!(whitespace_plugin.contains("surrounding whitespace"));

        let dup = check_bracket(
            AttrScope::Actions,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"a:b\""),
                s_punct(','),
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"c:d\""),
            ]),
        )
        .expect_err("duplicate on_plugin_event must be rejected");
        assert_eq!(
            dup,
            "duplicate `on_plugin_event` in #[draki(...)] attribute on #[draki_actions]"
        );

        let on_model = check_bracket(
            AttrScope::Model,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"spark-host:refresh\""),
            ]),
        )
        .expect_err("on_plugin_event on model must be rejected");
        assert!(on_model.contains("on #[draki_model]"));

        let on_enum = check_bracket(
            AttrScope::Enum,
            &draki_parens(vec![
                s_ident("on_plugin_event"),
                s_punct('='),
                s_lit("\"spark-host:refresh\""),
            ]),
        )
        .expect_err("on_plugin_event on enum must be rejected");
        assert!(on_enum.contains("not supported on #[draki_enum]"));
    }

    #[test]
    fn draki_enum_rejects_all_draki_helper_attributes() {
        let err_known = check_bracket(AttrScope::Enum, &draki_parens(vec![s_ident("set")]))
            .expect_err("draki_enum must reject #[draki(set)]");
        assert_eq!(
            err_known,
            "#[draki(...)] helper attributes are not supported on #[draki_enum] items"
        );

        let err_unknown = check_bracket(AttrScope::Enum, &draki_parens(vec![s_ident("rename")]))
            .expect_err("draki_enum must reject #[draki(rename)]");
        assert_eq!(
            err_unknown,
            "#[draki(...)] helper attributes are not supported on #[draki_enum] items"
        );
    }

    #[test]
    fn string_literal_and_rust_ident_helpers_handle_boundaries_escapes_crlf_and_raw_idents() {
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
        assert_eq!(
            parse_string_literal("\"on_\\\r\n   saved\"").as_deref(),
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
        assert_eq!(parse_string_literal("r#\"\"#").as_deref(), Some(""));
        assert_eq!(parse_string_literal("r##\"\"##").as_deref(), Some(""));
        assert_eq!(parse_string_literal("r#\"early\"#close\"#"), None);
        assert_eq!(parse_string_literal("r#\"mismatched\"##"), None);
        assert_eq!(parse_string_literal("r#\"unclosed"), None);
        assert_eq!(parse_string_literal("\"bad\\qescape\""), None);
        assert_eq!(parse_string_literal("\"unclosed"), None);
        assert_eq!(parse_string_literal("\"suffixed\"s"), None);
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
    fn duplicate_helpers_across_separate_attribute_groups_point_span_to_duplicate_item() {
        let pending_model = [
            PendingDraki {
                tokens: vec![
                    s_ident_at("draki", 10),
                    s_group_at('(', vec![s_ident_at("set", 11)], 12),
                ],
                span: 10,
            },
            PendingDraki {
                tokens: vec![
                    s_ident_at("draki", 20),
                    s_group_at('(', vec![s_ident_at("set", 21)], 22),
                ],
                span: 20,
            },
        ];
        let mut model_errs = Vec::new();
        let _ = validate_pending_model_attrs(&pending_model, &mut model_errs);
        assert_eq!(
            model_errs,
            vec![(
                "duplicate `set` in #[draki(...)] attribute on #[draki_model]".to_string(),
                SpanRange::new(21, 21),
            )]
        );

        let pending_actions = [
            PendingDraki {
                tokens: vec![
                    s_ident_at("draki", 30),
                    s_group_at(
                        '(',
                        vec![
                            s_ident_at("then", 31),
                            s_punct_at('=', 32),
                            s_lit_at("\"on_saved\"", 33),
                        ],
                        34,
                    ),
                ],
                span: 30,
            },
            PendingDraki {
                tokens: vec![
                    s_ident_at("draki", 40),
                    s_group_at(
                        '(',
                        vec![
                            s_ident_at("then", 41),
                            s_punct_at('=', 42),
                            s_lit_at("\"on_other\"", 43),
                        ],
                        44,
                    ),
                ],
                span: 40,
            },
        ];
        let mut action_errs = Vec::new();
        let _ = validate_pending_actions_attrs(&pending_actions, &mut action_errs);
        assert_eq!(
            action_errs,
            vec![(
                "duplicate `then` in #[draki(...)] attribute on #[draki_actions]".to_string(),
                SpanRange::new(41, 43),
            )]
        );
    }

    #[test]
    fn bool_and_plugin_event_type_classifiers_handle_qualified_paths_and_reject_invalid_types() {
        assert!(is_bool_type_tokens(&[s_ident("bool")]));
        assert!(is_bool_type_tokens(&[s_ident("r#bool")]));
        assert!(is_bool_type_tokens(&[s_group('(', vec![s_ident("bool")])]));
        assert!(is_bool_type_tokens(&[
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("core"),
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("primitive"),
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("bool"),
        ]));
        assert!(!is_bool_type_tokens(&[s_ident("i32")]));
        assert!(!is_bool_type_tokens(&[s_group(
            '(',
            vec![s_ident("bool"), s_punct(',')]
        )]));
        assert!(!is_bool_type_tokens(&[
            s_ident("Option"),
            s_punct('<'),
            s_ident("bool"),
            s_punct('>'),
        ]));

        assert!(!is_disallowed_plugin_event_param_type(&[s_ident("String")]));
        assert!(!is_disallowed_plugin_event_param_type(&[
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("std"),
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("string"),
            s_punct_joint(':'),
            s_punct(':'),
            s_ident("String"),
        ]));
        assert!(!is_disallowed_plugin_event_param_type(&[s_ident(
            "CustomPayloadAlias"
        )]));
        assert!(is_disallowed_plugin_event_param_type(&[
            s_punct('&'),
            s_ident("str")
        ]));
        assert!(is_disallowed_plugin_event_param_type(&[s_ident("i32")]));
        assert!(is_disallowed_plugin_event_param_type(&[
            s_ident("Vec"),
            s_punct('<'),
            s_ident("String"),
            s_punct('>'),
        ]));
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

        // 4. Non-bool `#[draki(toggle)]` field spans directly across the offending type slice.
        let mut bad_toggle_fields = s_draki_attr(vec![s_ident("toggle")]);
        bad_toggle_fields.extend([
            s_ident("pub"),
            s_ident("flag"),
            s_punct(':'),
            s_ident_at("Option", 70),
            s_punct_at('<', 71),
            s_ident_at("bool", 72),
            s_punct_at('>', 73),
        ]);
        let bad_toggle_diags = check_item_diags(
            AttrScope::Model,
            vec![
                s_ident("pub"),
                s_ident("struct"),
                s_ident("S"),
                s_group('{', bad_toggle_fields),
            ],
        );
        assert_eq!(
            bad_toggle_diags,
            vec![(
                "invalid #[draki(toggle)] field type `Option<bool>` on #[draki_model]; #[draki(toggle)] requires a `bool` field".to_string(),
                SpanRange::new(70, 73),
            )]
        );

        // 5. Tuple struct, unit struct, attribute-only missing item, and wrong item kind produce clear diagnostics.
        let attr_only_errs = check_item(
            AttrScope::Model,
            s_outer_attr(vec![
                s_ident("allow"),
                s_group('(', vec![s_ident("unused")]),
            ]),
        );
        assert_eq!(attr_only_errs, vec!["#[draki_model] expected a Rust item"]);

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

        // 6. #[draki_enum] rejects tuple/struct payload variants while allowing empty and raw-ident unit variants.
        let empty_enum = check_item(
            AttrScope::Enum,
            vec![
                s_ident("pub"),
                s_ident("enum"),
                s_ident("Never"),
                s_group('{', vec![]),
            ],
        );
        assert!(empty_enum.is_empty());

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

        // 7. #[draki_actions] handles `const` with `<`/`<<`/struct literals without desyncing, allows HRTB
        //    `impl dyn for<'a> Trait<'a>`, and rejects trait impls, `async fn` with #[draki(...)],
        //    non-`&mut self` receivers, `on_mount` extra args, self-referential `then`, and non-String `on_plugin_event` params.
        let mut const_then_method_body = vec![
            s_ident("const"),
            s_ident("MASK"),
            s_punct(':'),
            s_ident("u32"),
            s_punct('='),
            s_lit("1"),
            s_punct_joint('<'),
            s_punct('<'),
            s_lit("4"),
            s_punct(';'),
        ];
        const_then_method_body.extend(s_draki_attr(vec![s_ident("on_mount")]));
        const_then_method_body.extend([
            s_ident("pub"),
            s_ident("fn"),
            s_ident("init"),
            s_group('(', vec![s_punct('&'), s_ident("mut"), s_ident("self")]),
            s_group('{', vec![]),
        ]);
        assert!(
            check_item(
                AttrScope::Actions,
                vec![
                    s_ident("impl"),
                    s_ident("State"),
                    s_group('{', const_then_method_body),
                ],
            )
            .is_empty()
        );

        let hrtb_inherent_impl = check_item(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("dyn"),
                s_ident("for"),
                s_punct('<'),
                s_punct_joint('\''),
                s_ident("a"),
                s_punct('>'),
                s_ident("Runner"),
                s_punct('<'),
                s_punct_joint('\''),
                s_ident("a"),
                s_punct('>'),
                s_group('{', vec![]),
            ],
        );
        assert!(hrtb_inherent_impl.is_empty());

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

        let mut ref_self_body = s_draki_attr(vec![s_ident("on_mount")]);
        ref_self_body.extend([
            s_ident("pub"),
            s_ident("fn"),
            s_ident("read"),
            s_group('(', vec![s_punct_at('&', 81), s_ident_at("self", 82)]),
            s_group('{', vec![]),
        ]);
        let ref_self_diags = check_item_diags(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("State"),
                s_group('{', ref_self_body),
            ],
        );
        assert_eq!(
            ref_self_diags,
            vec![(
                "#[draki(...)] method `read` on #[draki_actions] must take `&mut self`".to_string(),
                SpanRange::new(81, 82),
            )]
        );

        let mut self_cycle_body = s_draki_attr(vec![
            s_ident("then"),
            s_punct('='),
            s_lit_at("\"r#match\"", 91),
        ]);
        self_cycle_body.extend([
            s_ident("pub"),
            s_ident("fn"),
            s_ident("r#match"),
            s_group('(', vec![s_punct('&'), s_ident("mut"), s_ident("self")]),
            s_group('{', vec![]),
        ]);
        let self_cycle_diags = check_item_diags(
            AttrScope::Actions,
            vec![
                s_ident("impl"),
                s_ident("State"),
                s_group('{', self_cycle_body),
            ],
        );
        assert_eq!(
            self_cycle_diags,
            vec![(
                "invalid #[draki(then = \"r#match\")] on #[draki_actions]; method `match` cannot reference itself as its own `then` callback".to_string(),
                SpanRange::new(91, 91),
            )]
        );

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
