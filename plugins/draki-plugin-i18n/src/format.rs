use std::collections::BTreeSet;
use std::fmt::Write as _;

use derive_more::Display;

use crate::error::I18nError;
use crate::locale::Locale;
use crate::plural::{PluralCategory, plural_category};

/// Fast byte scan checking whether `template` contains any ICU brace (`{` or `}`).
///
/// Templates without `{` or `}` are guaranteed static literals requiring zero ICU parsing
/// or formatting work.
#[inline]
pub(crate) fn has_icu_braces(template: &str) -> bool {
    template.bytes().any(|b| b == b'{' || b == b'}')
}

/// Typed interpolation argument value passed into ICU message formatting.
#[derive(Debug, Display, Clone, PartialEq)]
pub enum FormatValue {
    #[display("{_0}")]
    Str(String),
    #[display("{_0}")]
    Int(i64),
    #[display("{_0}")]
    Float(f64),
    #[display("{_0}")]
    Bool(bool),
}

impl FormatValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(*v as f64),
            Self::Float(v) => v.is_finite().then_some(*v),
            Self::Str(s) => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()),
            Self::Bool(_) => None,
        }
    }

    fn write_into(&self, out: &mut String) {
        match self {
            Self::Str(s) => out.push_str(s),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Self::Float(f) => {
                let _ = write!(out, "{f}");
            }
        }
    }
}

fn format_number_display(n: f64) -> String {
    // Strict `< i64::MAX as f64` because `i64::MAX as f64` rounds up to `2^63`.
    if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n < i64::MAX as f64 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

impl From<&str> for FormatValue {
    fn from(value: &str) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<String> for FormatValue {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<&String> for FormatValue {
    fn from(value: &String) -> Self {
        Self::Str(value.clone())
    }
}

impl From<i32> for FormatValue {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<i64> for FormatValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<u32> for FormatValue {
    fn from(value: u32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<usize> for FormatValue {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<f32> for FormatValue {
    fn from(value: f32) -> Self {
        Self::Float(f64::from(value))
    }
}

impl From<f64> for FormatValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<bool> for FormatValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

/// Builds a stack-allocated slice-compatible array of `(&str, FormatValue)` arguments.
///
/// Example: `engine.format("greeting", &i18n_args!("name" => "Ada", "count" => 3))`
#[macro_export]
macro_rules! i18n_args {
    () => {
        [] as [(&str, $crate::FormatValue); 0]
    };
    ($($key:expr => $val:expr),+ $(,)?) => {
        [$(($key, $crate::FormatValue::from($val))),+]
    };
}

/// Helper converting an iterator of `(K, V)` pairs into owned `(String, FormatValue)` arguments.
pub fn format_args_vec<K, V>(
    entries: impl IntoIterator<Item = (K, V)>,
) -> Vec<(String, FormatValue)>
where
    K: Into<String>,
    V: Into<FormatValue>,
{
    entries
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(String),
    Pound,
    Variable(String),
    Plural {
        var: String,
        offset: f64,
        branches: Vec<PluralBranch>,
    },
    Select {
        var: String,
        branches: Vec<SelectBranch>,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum PluralSelector {
    Exact(f64),
    Category(PluralCategory),
}

#[derive(Debug, Clone, PartialEq)]
struct PluralBranch {
    selector: PluralSelector,
    tokens: Vec<Token>,
}

#[derive(Debug, Clone, PartialEq)]
struct SelectBranch {
    case: String,
    tokens: Vec<Token>,
}

/// Parses and validates an ICU message template and returns the set of referenced variable names.
pub fn extract_placeholders(template: &str) -> Result<BTreeSet<String>, I18nError> {
    if !has_icu_braces(template) {
        return Ok(BTreeSet::new());
    }
    let tokens = Parser::new(template).parse_top_level()?;
    let mut vars = BTreeSet::new();
    collect_vars(&tokens, &mut vars);
    Ok(vars)
}

/// Validates an ICU message template syntax without evaluating it.
pub fn validate_template(template: &str) -> Result<(), I18nError> {
    if !has_icu_braces(template) {
        return Ok(());
    }
    let _ = Parser::new(template).parse_top_level()?;
    Ok(())
}

#[derive(Clone, Copy)]
enum ArgsRef<'a> {
    Borrowed(&'a [(&'a str, FormatValue)]),
    Owned(&'a [(String, FormatValue)]),
}

impl<'a> ArgsRef<'a> {
    fn find(self, name: &str) -> Option<&'a FormatValue> {
        match self {
            Self::Borrowed(slice) => slice.iter().rev().find(|(k, _)| *k == name).map(|(_, v)| v),
            Self::Owned(slice) => slice.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v),
        }
    }
}

struct RenderCtx<'a> {
    locale: &'a Locale,
    args: ArgsRef<'a>,
}

/// Formats an ICU message template for `locale` with typed slice arguments.
pub fn format_template(
    locale: &Locale,
    template: &str,
    args: &[(&str, FormatValue)],
) -> Result<String, I18nError> {
    if !has_icu_braces(template) {
        return Ok(template.to_string());
    }
    let tokens = Parser::new(template).parse_top_level()?;
    let mut out = String::with_capacity(template.len());
    let ctx = RenderCtx {
        locale,
        args: ArgsRef::Borrowed(args),
    };
    render_tokens(&tokens, &ctx, None, &mut out);
    Ok(out)
}

/// Formats an ICU message template for `locale` with owned `(String, FormatValue)` entries.
pub fn format_template_owned(
    locale: &Locale,
    template: &str,
    args: &[(String, FormatValue)],
) -> Result<String, I18nError> {
    if !has_icu_braces(template) {
        return Ok(template.to_string());
    }
    let tokens = Parser::new(template).parse_top_level()?;
    let mut out = String::with_capacity(template.len());
    let ctx = RenderCtx {
        locale,
        args: ArgsRef::Owned(args),
    };
    render_tokens(&tokens, &ctx, None, &mut out);
    Ok(out)
}

fn collect_vars(tokens: &[Token], out: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            Token::Literal(_) | Token::Pound => {}
            Token::Variable(name) => {
                out.insert(name.clone());
            }
            Token::Plural { var, branches, .. } => {
                out.insert(var.clone());
                for branch in branches {
                    collect_vars(&branch.tokens, out);
                }
            }
            Token::Select { var, branches } => {
                out.insert(var.clone());
                for branch in branches {
                    collect_vars(&branch.tokens, out);
                }
            }
        }
    }
}

fn render_tokens(
    tokens: &[Token],
    ctx: &RenderCtx<'_>,
    plural_number: Option<&str>,
    out: &mut String,
) {
    for token in tokens {
        match token {
            Token::Literal(text) => out.push_str(text),
            Token::Pound => match plural_number {
                Some(formatted) => out.push_str(formatted),
                None => out.push('#'),
            },
            Token::Variable(name) => match ctx.args.find(name) {
                Some(val) => val.write_into(out),
                None => {
                    out.push('{');
                    out.push_str(name);
                    out.push('}');
                }
            },
            Token::Plural {
                var,
                offset,
                branches,
            } => render_plural(var, *offset, branches, ctx, out),
            Token::Select { var, branches } => {
                render_select(var, branches, ctx, plural_number, out)
            }
        }
    }
}

fn render_plural(
    var: &str,
    offset: f64,
    branches: &[PluralBranch],
    ctx: &RenderCtx<'_>,
    out: &mut String,
) {
    let raw_num = ctx.args.find(var).and_then(FormatValue::as_f64);
    let chosen = select_plural_branch(branches, ctx.locale, raw_num, offset);
    let pound_str = raw_num.map(|n| format_number_display(n - offset));
    if let Some(branch) = chosen {
        render_tokens(&branch.tokens, ctx, pound_str.as_deref(), out);
    }
}

fn select_plural_branch<'a>(
    branches: &'a [PluralBranch],
    locale: &Locale,
    raw_num: Option<f64>,
    offset: f64,
) -> Option<&'a PluralBranch> {
    let fallback_other = || {
        branches
            .iter()
            .find(|b| b.selector == PluralSelector::Category(PluralCategory::Other))
    };

    let Some(n) = raw_num else {
        return fallback_other();
    };

    if let Some(exact) = branches.iter().find(|b| match b.selector {
        PluralSelector::Exact(target) => (target - n).abs() == 0.0,
        PluralSelector::Category(_) => false,
    }) {
        return Some(exact);
    }

    let adjusted = n - offset;
    if adjusted == 0.0
        && let Some(zero_branch) = branches
            .iter()
            .find(|b| b.selector == PluralSelector::Category(PluralCategory::Zero))
    {
        return Some(zero_branch);
    }

    let cat = plural_category(locale, adjusted);
    branches
        .iter()
        .find(|b| b.selector == PluralSelector::Category(cat))
        .or_else(fallback_other)
}

fn render_select(
    var: &str,
    branches: &[SelectBranch],
    ctx: &RenderCtx<'_>,
    plural_number: Option<&str>,
    out: &mut String,
) {
    let chosen = match ctx.args.find(var) {
        Some(FormatValue::Str(s)) => branches.iter().find(|b| b.case == *s),
        Some(FormatValue::Bool(flag)) => {
            let key = if *flag { "true" } else { "false" };
            branches.iter().find(|b| b.case == key)
        }
        Some(other) => {
            let key = other.to_string();
            branches.iter().find(|b| b.case == key)
        }
        None => None,
    }
    .or_else(|| branches.iter().find(|b| b.case == "other"));

    if let Some(branch) = chosen {
        render_tokens(&branch.tokens, ctx, plural_number, out);
    }
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn err(&self, message: impl Into<String>) -> I18nError {
        I18nError::MessageSyntax {
            template: self.src.to_string(),
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        let mut chars = self.src[self.pos..].chars();
        chars.next()?;
        chars.next()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn parse_top_level(&mut self) -> Result<Vec<Token>, I18nError> {
        let tokens = self.parse_tokens(0, false, 0)?;
        if self.pos < self.src.len() {
            return Err(self.err("unexpected trailing closing brace `}`"));
        }
        Ok(tokens)
    }

    fn count_unmatched_closing_braces_ahead(
        &self,
        start_pos: usize,
        enclosing_escaped_open: usize,
    ) -> usize {
        let bytes = self.src.as_bytes();
        let mut i = start_pos;
        let mut open: usize = 0;
        let mut local_escaped_open: usize = 0;
        let mut outer_escaped_open: usize = enclosing_escaped_open;
        let mut unmatched_closes: usize = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                        local_escaped_open += 1;
                        i += 2;
                    } else {
                        open += 1;
                        i += 1;
                    }
                }
                b'}' => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'}' && local_escaped_open > 0 {
                        local_escaped_open -= 1;
                        i += 2;
                    } else if open > 0 {
                        open -= 1;
                        i += 1;
                    } else if i + 1 < bytes.len() && bytes[i + 1] == b'}' && outer_escaped_open > 0
                    {
                        outer_escaped_open -= 1;
                        i += 2;
                    } else {
                        unmatched_closes += 1;
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        }
        unmatched_closes
    }

    fn parse_tokens(
        &mut self,
        brace_depth: usize,
        in_plural: bool,
        enclosing_escaped_open: usize,
    ) -> Result<Vec<Token>, I18nError> {
        let stop_at_brace = brace_depth > 0;
        let mut tokens = Vec::new();
        let mut literal = String::new();
        let mut local_escaped_open: usize = 0;

        while let Some(ch) = self.peek() {
            match ch {
                '{' => {
                    if self.peek_second() == Some('{') {
                        self.next_char();
                        self.next_char();
                        literal.push('{');
                        local_escaped_open += 1;
                    } else {
                        flush_literal(&mut literal, &mut tokens);
                        tokens.push(self.parse_placeholder(
                            brace_depth,
                            in_plural,
                            enclosing_escaped_open + local_escaped_open,
                        )?);
                    }
                }
                '}' => {
                    if !stop_at_brace {
                        if self.peek_second() == Some('}') {
                            self.next_char();
                            self.next_char();
                            literal.push('}');
                            local_escaped_open = local_escaped_open.saturating_sub(1);
                        } else {
                            return Err(self.err("unmatched closing brace `}`"));
                        }
                    } else if self.peek_second() == Some('}')
                        && self.count_unmatched_closing_braces_ahead(
                            self.pos + 2,
                            enclosing_escaped_open,
                        ) >= brace_depth
                    {
                        self.next_char();
                        self.next_char();
                        literal.push('}');
                        local_escaped_open = local_escaped_open.saturating_sub(1);
                    } else {
                        flush_literal(&mut literal, &mut tokens);
                        return Ok(tokens);
                    }
                }
                '\\' if in_plural && matches!(self.peek_second(), Some('#') | Some('\\')) => {
                    self.next_char();
                    if let Some(escaped) = self.next_char() {
                        literal.push(escaped);
                    }
                }
                '#' if in_plural => {
                    self.next_char();
                    flush_literal(&mut literal, &mut tokens);
                    tokens.push(Token::Pound);
                }
                _ => {
                    self.next_char();
                    literal.push(ch);
                }
            }
        }

        if stop_at_brace {
            return Err(self.err("unclosed `{` block"));
        }
        flush_literal(&mut literal, &mut tokens);
        Ok(tokens)
    }

    fn parse_placeholder(
        &mut self,
        brace_depth: usize,
        in_plural: bool,
        enclosing_escaped_open: usize,
    ) -> Result<Token, I18nError> {
        self.expect_char('{')?;
        self.skip_whitespace();
        let var = self.parse_identifier()?;
        self.skip_whitespace();

        match self.peek() {
            Some('}') => {
                self.next_char();
                Ok(Token::Variable(var))
            }
            Some(',') => {
                self.next_char();
                self.skip_whitespace();
                let kind = self.parse_identifier()?;
                self.skip_whitespace();
                self.expect_char(',')?;
                self.skip_whitespace();
                match kind.as_str() {
                    "plural" => self.parse_plural(var, brace_depth + 1, enclosing_escaped_open),
                    "select" => {
                        self.parse_select(var, brace_depth + 1, in_plural, enclosing_escaped_open)
                    }
                    other => Err(self.err(format!("unsupported ICU formatter kind `{other}`"))),
                }
            }
            _ => Err(self.err("expected `}` or `,` after placeholder variable name")),
        }
    }

    fn parse_plural(
        &mut self,
        var: String,
        brace_depth: usize,
        enclosing_escaped_open: usize,
    ) -> Result<Token, I18nError> {
        let mut offset = 0.0;
        let mut branches = Vec::new();
        let mut has_other = false;

        self.skip_whitespace();
        if self.src[self.pos..].starts_with("offset:") {
            self.pos += "offset:".len();
            self.skip_whitespace();
            offset = self.parse_number()?;
            self.skip_whitespace();
        }

        while let Some(ch) = self.peek() {
            if ch == '}' {
                self.next_char();
                if !has_other {
                    return Err(self.err("plural block must contain an `other` branch"));
                }
                return Ok(Token::Plural {
                    var,
                    offset,
                    branches,
                });
            }

            let selector = if ch == '=' {
                self.next_char();
                PluralSelector::Exact(self.parse_number()?)
            } else {
                let name = self.parse_identifier()?;
                let cat = PluralCategory::parse(&name)
                    .ok_or_else(|| self.err(format!("unknown plural selector `{name}`")))?;
                if cat == PluralCategory::Other {
                    has_other = true;
                }
                PluralSelector::Category(cat)
            };

            self.skip_whitespace();
            self.expect_char('{')?;
            let body = self.parse_tokens(brace_depth + 1, true, enclosing_escaped_open)?;
            self.expect_char('}')?;
            branches.push(PluralBranch {
                selector,
                tokens: body,
            });
            self.skip_whitespace();
        }

        Err(self.err("unclosed plural block"))
    }

    fn parse_select(
        &mut self,
        var: String,
        brace_depth: usize,
        in_plural: bool,
        enclosing_escaped_open: usize,
    ) -> Result<Token, I18nError> {
        let mut branches = Vec::new();
        let mut has_other = false;

        self.skip_whitespace();
        while let Some(ch) = self.peek() {
            if ch == '}' {
                self.next_char();
                if !has_other {
                    return Err(self.err("select block must contain an `other` branch"));
                }
                return Ok(Token::Select { var, branches });
            }

            let case = self.parse_select_case()?;
            if case == "other" {
                has_other = true;
            }
            self.skip_whitespace();
            self.expect_char('{')?;
            let body = self.parse_tokens(brace_depth + 1, in_plural, enclosing_escaped_open)?;
            self.expect_char('}')?;
            branches.push(SelectBranch { case, tokens: body });
            self.skip_whitespace();
        }

        Err(self.err("unclosed select block"))
    }

    fn expect_char(&mut self, expected: char) -> Result<(), I18nError> {
        match self.next_char() {
            Some(ch) if ch == expected => Ok(()),
            _ => Err(self.err(format!("expected `{expected}`"))),
        }
    }

    fn parse_identifier(&mut self) -> Result<String, I18nError> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(self.err("expected identifier"));
        }
        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_select_case(&mut self) -> Result<String, I18nError> {
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if !ch.is_whitespace() && ch != '{' && ch != '}' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == start {
            return Err(self.err("expected select branch selector"));
        }
        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_number(&mut self) -> Result<f64, I18nError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        let mut saw_digit = false;
        let mut saw_dot = false;
        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else if ch == '.' && !saw_dot {
                saw_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !saw_digit {
            return Err(self.err("expected numeric literal"));
        }
        let val = self.src[start..self.pos]
            .parse::<f64>()
            .map_err(|_| self.err("invalid numeric literal"))?;
        if !val.is_finite() {
            return Err(self.err("invalid numeric literal"));
        }
        Ok(val)
    }
}

fn flush_literal(literal: &mut String, tokens: &mut Vec<Token>) {
    if !literal.is_empty() {
        tokens.push(Token::Literal(std::mem::take(literal)));
    }
}
