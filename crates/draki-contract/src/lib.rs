//! Zero-dependency marker proc-macros for Draki Rust-owned ViewModels & Actions.
//!
//! - `#[draki_model]` strips `#[draki(...)]` field attributes (e.g. `#[draki(set)]`, `#[draki(toggle)]`)
//!   after `draki build` reads them to generate typed `.draki/*.gen.ts` bindings and Rust `Message`/`update()`.
//! - `#[draki_actions]` strips `#[draki(...)]` method attributes (e.g. `#[draki(then = "on_saved")]`, `#[draki(on_mount, then = "on_loaded")]`).
//! - `#[draki_enum]` marks a Rust enum for TS union export and `AsRef<str>` generation.

use proc_macro::{Group, TokenStream, TokenTree};

/// Strip `#[draki(...)]` helper attributes recursively from a token stream.
fn strip_draki_attrs(stream: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = stream.into_iter().collect();
    let mut out: Vec<TokenTree> = Vec::with_capacity(tokens.len());
    let mut i = 0;

    while i < tokens.len() {
        if is_draki_attr(&tokens, i) {
            i += 2; // Skip `#` and `[draki(...)]`
            continue;
        }
        match &tokens[i] {
            TokenTree::Group(group) => {
                let inner = strip_draki_attrs(group.stream());
                let mut rebuilt = Group::new(group.delimiter(), inner);
                rebuilt.set_span(group.span());
                out.push(TokenTree::Group(rebuilt));
            }
            other => out.push(other.clone()),
        }
        i += 1;
    }

    out.into_iter().collect()
}

fn is_draki_attr(tokens: &[TokenTree], idx: usize) -> bool {
    if idx + 1 >= tokens.len() {
        return false;
    }
    let TokenTree::Punct(p) = &tokens[idx] else {
        return false;
    };
    if p.as_char() != '#' {
        return false;
    }
    let TokenTree::Group(g) = &tokens[idx + 1] else {
        return false;
    };
    if g.delimiter() != proc_macro::Delimiter::Bracket {
        return false;
    }
    match g.stream().into_iter().next() {
        Some(TokenTree::Ident(id)) => id.to_string() == "draki",
        _ => false,
    }
}

/// Marks a Rust state struct as the Single Source of Truth for a Draki page or layout.
#[proc_macro_attribute]
pub fn draki_model(_attr: TokenStream, item: TokenStream) -> TokenStream {
    strip_draki_attrs(item)
}

/// Marks an `impl` block whose `pub fn` methods are exported as typed Draki getters or actions.
#[proc_macro_attribute]
pub fn draki_actions(_attr: TokenStream, item: TokenStream) -> TokenStream {
    strip_draki_attrs(item)
}

/// Marks a Rust enum for TypeScript string-union export and `AsRef<str>` codegen (`data-[key=val]`).
#[proc_macro_attribute]
pub fn draki_enum(_attr: TokenStream, item: TokenStream) -> TokenStream {
    strip_draki_attrs(item)
}
