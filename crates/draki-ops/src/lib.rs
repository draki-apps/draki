//! Pure, borrow-friendly derivation operators for Draki frontend expressions.
//!
//! Every operator accepts references/owned values uniformly via `AsRef<str>` /
//! `AsRef<[T]>` so `@draki/iced-core` and `@draki/gpui-core` can emit 1-to-1
//! calls with zero type-coercion guesswork and zero panics on UTF-8, empty, or
//! non-finite (`NaN`/`Inf`) inputs.

use std::fmt::{Display, Write as _};

// ---------------------------------------------------------------------------
// Strings
// ---------------------------------------------------------------------------

pub fn str_eq(a: impl AsRef<str>, b: impl AsRef<str>) -> bool {
    a.as_ref() == b.as_ref()
}

pub fn str_ne(a: impl AsRef<str>, b: impl AsRef<str>) -> bool {
    a.as_ref() != b.as_ref()
}

pub fn str_contains(haystack: impl AsRef<str>, needle: impl AsRef<str>) -> bool {
    haystack.as_ref().contains(needle.as_ref())
}

pub fn str_starts_with(haystack: impl AsRef<str>, prefix: impl AsRef<str>) -> bool {
    haystack.as_ref().starts_with(prefix.as_ref())
}

pub fn str_ends_with(haystack: impl AsRef<str>, suffix: impl AsRef<str>) -> bool {
    haystack.as_ref().ends_with(suffix.as_ref())
}

/// Case-insensitive substring search with **zero heap allocations**.
///
/// ASCII inputs use a byte-window `eq_ignore_ascii_case` fast path. Any
/// non-ASCII input is compared over a stack-only Unicode case-folded char
/// stream (see [`FoldedStrIter`]), so `"STRASSE"` contains `"straße"` and
/// `"aßb"` contains `"sb"` (matches may start mid-expansion).
pub fn str_contains_ci(haystack: impl AsRef<str>, needle: impl AsRef<str>) -> bool {
    let (h, n) = (haystack.as_ref(), needle.as_ref());
    if n.is_empty() {
        return true;
    }
    if h.is_ascii() && n.is_ascii() {
        let (hb, nb) = (h.as_bytes(), n.as_bytes());
        return hb.len() >= nb.len() && hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb));
    }
    let mut hay = FoldedStrIter::new(h);
    loop {
        if folded_starts_with(hay.clone(), FoldedStrIter::new(n)) {
            return true;
        }
        if hay.next().is_none() {
            return false;
        }
    }
}

/// Case-insensitive (Unicode case-folded) equality with **zero heap allocations**.
pub fn str_eq_ci(a: impl AsRef<str>, b: impl AsRef<str>) -> bool {
    let (a, b) = (a.as_ref(), b.as_ref());
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    FoldedStrIter::new(a).eq(FoldedStrIter::new(b))
}

/// Case-insensitive (Unicode case-folded) inequality with **zero heap allocations**.
pub fn str_ne_ci(a: impl AsRef<str>, b: impl AsRef<str>) -> bool {
    !str_eq_ci(a, b)
}

/// Case-insensitive (Unicode case-folded) prefix test with **zero heap allocations**.
pub fn str_starts_with_ci(haystack: impl AsRef<str>, prefix: impl AsRef<str>) -> bool {
    let (h, p) = (haystack.as_ref(), prefix.as_ref());
    if p.is_empty() {
        return true;
    }
    if h.is_ascii() && p.is_ascii() {
        return h.len() >= p.len() && h.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes());
    }
    folded_starts_with(FoldedStrIter::new(h), FoldedStrIter::new(p))
}

/// Case-insensitive (Unicode case-folded) suffix test with **zero heap allocations**.
pub fn str_ends_with_ci(haystack: impl AsRef<str>, suffix: impl AsRef<str>) -> bool {
    let (h, s) = (haystack.as_ref(), suffix.as_ref());
    if s.is_empty() {
        return true;
    }
    if h.is_ascii() && s.is_ascii() {
        return h.len() >= s.len()
            && h.as_bytes()[h.len() - s.len()..].eq_ignore_ascii_case(s.as_bytes());
    }
    let h_len = FoldedStrIter::new(h).count();
    let s_len = FoldedStrIter::new(s).count();
    if h_len < s_len {
        return false;
    }
    let mut hay = FoldedStrIter::new(h);
    for _ in 0..(h_len - s_len) {
        let _ = hay.next();
    }
    hay.eq(FoldedStrIter::new(s))
}

fn folded_starts_with(mut hay: FoldedStrIter<'_>, prefix: FoldedStrIter<'_>) -> bool {
    for pc in prefix {
        if hay.next() != Some(pc) {
            return false;
        }
    }
    true
}

/// Fixed-capacity stack buffer holding the remaining chars of one fold expansion.
#[derive(Clone, Copy)]
struct FoldBuf {
    chars: [char; 3],
    pos: u8,
    len: u8,
}

impl FoldBuf {
    const fn new(chars: [char; 3], len: u8) -> Self {
        Self { chars, pos: 0, len }
    }

    fn next(&mut self) -> Option<char> {
        if self.pos < self.len {
            let c = self.chars[self.pos as usize];
            self.pos += 1;
            Some(c)
        } else {
            None
        }
    }
}

/// Pending output of the char currently being folded.
#[derive(Clone)]
enum FoldPending {
    Empty,
    Special(FoldBuf),
    Lower(std::char::ToLowercase),
}

/// Stack-only iterator yielding the Unicode case-folded chars of a `&str`.
///
/// Applies ASCII lowercasing, the full `CaseFolding.txt` `C`/`F` mappings
/// where they differ from `char::to_lowercase` (see [`special_fold`]), and
/// `char::to_lowercase` for every other char. `Clone` is cheap (no heap), so
/// substring search can probe from any position — including mid-expansion.
#[derive(Clone)]
struct FoldedStrIter<'a> {
    src: std::str::Chars<'a>,
    pending: FoldPending,
}

impl<'a> FoldedStrIter<'a> {
    fn new(s: &'a str) -> Self {
        Self {
            src: s.chars(),
            pending: FoldPending::Empty,
        }
    }
}

impl Iterator for FoldedStrIter<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        let pending = match &mut self.pending {
            FoldPending::Empty => None,
            FoldPending::Special(buf) => buf.next(),
            FoldPending::Lower(lower) => lower.next(),
        };
        if pending.is_some() {
            return pending;
        }
        self.pending = FoldPending::Empty;
        let c = self.src.next()?;
        if c.is_ascii() {
            return Some(c.to_ascii_lowercase());
        }
        if let Some(mut buf) = special_fold(c) {
            let first = buf.next();
            self.pending = FoldPending::Special(buf);
            return first;
        }
        let mut lower = c.to_lowercase();
        let first = lower.next();
        self.pending = FoldPending::Lower(lower);
        first
    }
}

const fn fold1(a: char) -> Option<FoldBuf> {
    Some(FoldBuf::new([a, '\0', '\0'], 1))
}

const fn fold2(a: char, b: char) -> Option<FoldBuf> {
    Some(FoldBuf::new([a, b, '\0'], 2))
}

const fn fold3(a: char, b: char, c: char) -> Option<FoldBuf> {
    Some(FoldBuf::new([a, b, c], 3))
}

/// `CaseFolding.txt` status `C`/`F` mappings whose result differs from
/// `char::to_lowercase` (everything else folds via `to_lowercase`).
fn special_fold(c: char) -> Option<FoldBuf> {
    const IOTA: char = '\u{03B9}';
    match c {
        // Latin (Unicode 15.1.0 CaseFolding C+F plus U+1DF95 from Unicode 17/18)
        '\u{00B5}' => fold1('\u{03BC}'), // µ -> μ
        '\u{00DF}' | '\u{1E9E}' | '\u{1DF95}' => fold2('s', 's'), // ß ẞ 𝾕 -> ss
        '\u{0149}' => fold2('\u{02BC}', 'n'), // ŉ -> ʼn
        '\u{017F}' => fold1('s'),        // ſ -> s
        '\u{01F0}' => fold2('j', '\u{030C}'), // ǰ
        '\u{1E96}' => fold2('h', '\u{0331}'), // ẖ
        '\u{1E97}' => fold2('t', '\u{0308}'), // ẗ
        '\u{1E98}' => fold2('w', '\u{030A}'), // ẘ
        '\u{1E99}' => fold2('y', '\u{030A}'), // ẙ
        '\u{1E9A}' => fold2('a', '\u{02BE}'), // ẚ
        '\u{1E9B}' => fold1('\u{1E61}'), // ẛ -> ṡ
        '\u{FB00}' => fold2('f', 'f'),   // ﬀ
        '\u{FB01}' => fold2('f', 'i'),   // ﬁ
        '\u{FB02}' => fold2('f', 'l'),   // ﬂ
        '\u{FB03}' => fold3('f', 'f', 'i'), // ﬃ
        '\u{FB04}' => fold3('f', 'f', 'l'), // ﬄ
        '\u{FB05}' | '\u{FB06}' => fold2('s', 't'), // ﬅ ﬆ
        // Greek
        '\u{0345}' | '\u{1FBE}' => fold1(IOTA), // ypogegrammeni, prosgegrammeni -> ι
        '\u{0390}' => fold3(IOTA, '\u{0308}', '\u{0301}'), // ΐ
        '\u{03B0}' => fold3('\u{03C5}', '\u{0308}', '\u{0301}'), // ΰ
        '\u{03C2}' => fold1('\u{03C3}'),        // ς -> σ
        '\u{03D0}' => fold1('\u{03B2}'),        // ϐ -> β
        '\u{03D1}' => fold1('\u{03B8}'),        // ϑ -> θ
        '\u{03D5}' => fold1('\u{03C6}'),        // ϕ -> φ
        '\u{03D6}' => fold1('\u{03C0}'),        // ϖ -> π
        '\u{03F0}' => fold1('\u{03BA}'),        // ϰ -> κ
        '\u{03F1}' => fold1('\u{03C1}'),        // ϱ -> ρ
        '\u{03F5}' => fold1('\u{03B5}'),        // ϵ -> ε
        '\u{1F50}' => fold2('\u{03C5}', '\u{0313}'),
        '\u{1F52}' => fold3('\u{03C5}', '\u{0313}', '\u{0300}'),
        '\u{1F54}' => fold3('\u{03C5}', '\u{0313}', '\u{0301}'),
        '\u{1F56}' => fold3('\u{03C5}', '\u{0313}', '\u{0342}'),
        '\u{1F80}'..='\u{1FAF}' => {
            // ᾀ..ᾯ -> (ἀ..ἇ | ἠ..ἧ | ὠ..ὧ) + ι
            let off = c as u32 - 0x1F80;
            let base = [0x1F00, 0x1F20, 0x1F60][(off / 16) as usize] + off % 8;
            fold2(char::from_u32(base).unwrap_or(c), IOTA)
        }
        '\u{1FB2}' => fold2('\u{1F70}', IOTA),
        '\u{1FB3}' | '\u{1FBC}' => fold2('\u{03B1}', IOTA),
        '\u{1FB4}' => fold2('\u{03AC}', IOTA),
        '\u{1FB6}' => fold2('\u{03B1}', '\u{0342}'),
        '\u{1FB7}' => fold3('\u{03B1}', '\u{0342}', IOTA),
        '\u{1FC2}' => fold2('\u{1F74}', IOTA),
        '\u{1FC3}' | '\u{1FCC}' => fold2('\u{03B7}', IOTA),
        '\u{1FC4}' => fold2('\u{03AE}', IOTA),
        '\u{1FC6}' => fold2('\u{03B7}', '\u{0342}'),
        '\u{1FC7}' => fold3('\u{03B7}', '\u{0342}', IOTA),
        '\u{1FD2}' => fold3(IOTA, '\u{0308}', '\u{0300}'),
        '\u{1FD3}' => fold3(IOTA, '\u{0308}', '\u{0301}'),
        '\u{1FD6}' => fold2(IOTA, '\u{0342}'),
        '\u{1FD7}' => fold3(IOTA, '\u{0308}', '\u{0342}'),
        '\u{1FE2}' => fold3('\u{03C5}', '\u{0308}', '\u{0300}'),
        '\u{1FE3}' => fold3('\u{03C5}', '\u{0308}', '\u{0301}'),
        '\u{1FE4}' => fold2('\u{03C1}', '\u{0313}'),
        '\u{1FE6}' => fold2('\u{03C5}', '\u{0342}'),
        '\u{1FE7}' => fold3('\u{03C5}', '\u{0308}', '\u{0342}'),
        '\u{1FF2}' => fold2('\u{1F7C}', IOTA),
        '\u{1FF3}' | '\u{1FFC}' => fold2('\u{03C9}', IOTA),
        '\u{1FF4}' => fold2('\u{03CE}', IOTA),
        '\u{1FF6}' => fold2('\u{03C9}', '\u{0342}'),
        '\u{1FF7}' => fold3('\u{03C9}', '\u{0342}', IOTA),
        // Cyrillic small-letter variants
        '\u{1C80}' => fold1('\u{0432}'),
        '\u{1C81}' => fold1('\u{0434}'),
        '\u{1C82}' => fold1('\u{043E}'),
        '\u{1C83}' => fold1('\u{0441}'),
        '\u{1C84}' | '\u{1C85}' => fold1('\u{0442}'),
        '\u{1C86}' => fold1('\u{044A}'),
        '\u{1C87}' => fold1('\u{0463}'),
        '\u{1C88}' => fold1('\u{A64B}'),
        // Armenian ligatures
        '\u{0587}' => fold2('\u{0565}', '\u{0582}'), // և
        '\u{FB13}' => fold2('\u{0574}', '\u{0576}'), // ﬓ
        '\u{FB14}' => fold2('\u{0574}', '\u{0565}'), // ﬔ
        '\u{FB15}' => fold2('\u{0574}', '\u{056B}'), // ﬕ
        '\u{FB16}' => fold2('\u{057E}', '\u{0576}'), // ﬖ
        '\u{FB17}' => fold2('\u{0574}', '\u{056D}'), // ﬗ
        _ => None,
    }
}

pub fn str_to_lower(s: impl AsRef<str>) -> String {
    s.as_ref().to_lowercase()
}

pub fn str_to_upper(s: impl AsRef<str>) -> String {
    s.as_ref().to_uppercase()
}

pub fn str_trim(s: impl AsRef<str>) -> String {
    s.as_ref().trim().to_string()
}

pub fn str_is_empty(s: impl AsRef<str>) -> bool {
    s.as_ref().is_empty()
}

pub fn str_len(s: impl AsRef<str>) -> usize {
    let s = s.as_ref();
    if s.is_ascii() {
        return s.len();
    }
    s.chars().count()
}

pub fn str_concat(a: impl AsRef<str>, b: impl AsRef<str>) -> String {
    let mut out = String::with_capacity(a.as_ref().len() + b.as_ref().len());
    out.push_str(a.as_ref());
    out.push_str(b.as_ref());
    out
}

pub fn str_fmt(prefix: impl AsRef<str>, val: impl Display, suffix: impl AsRef<str>) -> String {
    format!("{}{val}{}", prefix.as_ref(), suffix.as_ref())
}

pub fn num_fmt(val: f32, suffix: impl AsRef<str>) -> String {
    let suffix = suffix.as_ref();
    let base_cap = if val.is_finite() && val.abs() >= 1.0e15 {
        48
    } else {
        24
    };
    let mut out = String::with_capacity(base_cap + suffix.len());
    if val.is_finite() {
        let nearest = val.round();
        if (val - nearest).abs() <= 1e-4 && nearest.abs() < 1.0e15 {
            let _ = write!(out, "{}", nearest as i64);
        } else {
            let _ = write!(out, "{val:.4}");
            if out.contains('.') {
                let without_zeros = out.trim_end_matches('0');
                let trimmed_len = without_zeros
                    .strip_suffix('.')
                    .unwrap_or(without_zeros)
                    .len();
                out.truncate(trimmed_len);
            }
        }
    } else {
        let _ = write!(out, "{val}");
    }
    out.push_str(suffix);
    out
}

pub fn unwrap_or<T: Clone>(opt: Option<T>, default: T) -> T {
    opt.unwrap_or(default)
}

// ---------------------------------------------------------------------------
// Booleans & selection
// ---------------------------------------------------------------------------

pub fn not(v: bool) -> bool {
    !v
}

pub fn and(a: bool, b: bool) -> bool {
    a && b
}

pub fn or(a: bool, b: bool) -> bool {
    a || b
}

pub fn select_str(cond: bool, when_true: impl AsRef<str>, when_false: impl AsRef<str>) -> String {
    if cond {
        when_true.as_ref().to_string()
    } else {
        when_false.as_ref().to_string()
    }
}

pub fn select<T>(cond: bool, when_true: T, when_false: T) -> T {
    if cond { when_true } else { when_false }
}

// ---------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------

pub fn num_eq(a: f64, b: f64) -> bool {
    a == b
}

pub fn num_ne(a: f64, b: f64) -> bool {
    a != b
}

pub fn num_gt(a: f64, b: f64) -> bool {
    a > b
}

pub fn num_gte(a: f64, b: f64) -> bool {
    a >= b
}

pub fn num_lt(a: f64, b: f64) -> bool {
    a < b
}

pub fn num_lte(a: f64, b: f64) -> bool {
    a <= b
}

pub fn num_add(a: f64, b: f64) -> f64 {
    a + b
}

pub fn num_sub(a: f64, b: f64) -> f64 {
    a - b
}

pub fn num_mul(a: f64, b: f64) -> f64 {
    a * b
}

pub fn num_div(a: f64, b: f64) -> f64 {
    if b == 0.0 { 0.0 } else { a / b }
}

pub fn num_rem(a: f64, b: f64) -> f64 {
    if b == 0.0 { 0.0 } else { a % b }
}

pub fn num_neg(a: f64) -> f64 {
    -a
}

pub fn num_abs(a: f64) -> f64 {
    a.abs()
}

/// IEEE/JS-compatible minimum that propagates `NaN` (unlike `f64::min`).
pub fn num_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (a == 0.0 && b == 0.0 && a.is_sign_negative()) {
        a
    } else {
        b
    }
}

/// IEEE/JS-compatible maximum that propagates `NaN` (unlike `f64::max`).
pub fn num_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b || (a == 0.0 && b == 0.0 && a.is_sign_positive()) {
        a
    } else {
        b
    }
}

/// Panic-free numeric clamp: propagates `NaN` and normalizes inverted `min > max` bounds
/// (unlike `f64::clamp`, which panics on `NaN` bounds or `min > max`).
pub fn num_clamp(val: f64, min: f64, max: f64) -> f64 {
    if val.is_nan() || min.is_nan() || max.is_nan() {
        return f64::NAN;
    }
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    if val < lo {
        lo
    } else if val > hi {
        hi
    } else {
        val
    }
}

pub fn num_floor(a: f64) -> f64 {
    a.floor()
}

pub fn num_ceil(a: f64) -> f64 {
    a.ceil()
}

pub fn num_round(a: f64) -> f64 {
    a.round()
}

// ---------------------------------------------------------------------------
// Collections (Map / Filter / Reduce / Find / Reverse / Count)
// ---------------------------------------------------------------------------

pub fn filter<T: Clone>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> Vec<T> {
    list.as_ref()
        .iter()
        .filter(|item| pred(item))
        .cloned()
        .collect()
}

/// Borrowing [`filter`]: returns references to matching elements without cloning.
///
/// Takes `&'a [T]` (not `impl AsRef`) so `&Vec<T>`, `&[T]`, `&&[T]`, `&&Vec<T>`
/// and `&[T; N]` all coerce while the result keeps the source lifetime `'a`.
/// `T` needs no `Clone` bound.
// The explicit `'a` is the documented contract: results borrow from `list`.
#[allow(clippy::needless_lifetimes)]
pub fn filter_ref<'a, T>(list: &'a [T], pred: impl Fn(&T) -> bool) -> Vec<&'a T> {
    list.iter().filter(|item| pred(item)).collect()
}

pub fn map<T, U>(list: impl AsRef<[T]>, f: impl Fn(&T) -> U) -> Vec<U> {
    list.as_ref().iter().map(f).collect()
}

pub fn reduce<T, A>(list: impl AsRef<[T]>, init: A, f: impl Fn(A, &T) -> A) -> A {
    list.as_ref().iter().fold(init, f)
}

pub fn find<T: Clone>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> Option<T> {
    list.as_ref().iter().find(|item| pred(item)).cloned()
}

/// Borrowing [`find`]: returns a reference to the first matching element without cloning.
#[allow(clippy::needless_lifetimes)]
pub fn find_ref<'a, T>(list: &'a [T], pred: impl Fn(&T) -> bool) -> Option<&'a T> {
    list.iter().find(|item| pred(item))
}

pub fn any<T>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> bool {
    list.as_ref().iter().any(pred)
}

pub fn all<T>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> bool {
    list.as_ref().iter().all(pred)
}

pub fn count<T>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> usize {
    list.as_ref().iter().filter(|item| pred(item)).count()
}

pub fn reverse<T: Clone>(list: impl AsRef<[T]>) -> Vec<T> {
    list.as_ref().iter().rev().cloned().collect()
}

pub fn len<T>(list: impl AsRef<[T]>) -> usize {
    list.as_ref().len()
}

pub fn is_empty<T>(list: impl AsRef<[T]>) -> bool {
    list.as_ref().is_empty()
}

pub fn get<T: Clone>(list: impl AsRef<[T]>, idx: usize) -> Option<T> {
    list.as_ref().get(idx).cloned()
}

/// Borrowing [`get`]: returns a reference to the element at `idx` without cloning.
#[allow(clippy::needless_lifetimes)]
pub fn get_ref<'a, T>(list: &'a [T], idx: usize) -> Option<&'a T> {
    list.get(idx)
}

/// Safe float-indexed lookup (`None` on `NaN`, `±Inf`, negative, or out-of-bounds indices).
pub fn get_f64<T: Clone>(list: impl AsRef<[T]>, idx: f64) -> Option<T> {
    if !idx.is_finite() || idx < 0.0 || idx >= (usize::MAX as f64) {
        return None;
    }
    list.as_ref().get(idx as usize).cloned()
}

pub fn first<T: Clone>(list: impl AsRef<[T]>) -> Option<T> {
    list.as_ref().first().cloned()
}

#[allow(clippy::needless_lifetimes)]
pub fn first_ref<'a, T>(list: &'a [T]) -> Option<&'a T> {
    list.first()
}

pub fn last<T: Clone>(list: impl AsRef<[T]>) -> Option<T> {
    list.as_ref().last().cloned()
}

#[allow(clippy::needless_lifetimes)]
pub fn last_ref<'a, T>(list: &'a [T]) -> Option<&'a T> {
    list.last()
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

pub fn is_some<T>(opt: &Option<T>) -> bool {
    opt.is_some()
}

pub fn is_none<T>(opt: &Option<T>) -> bool {
    opt.is_none()
}

pub fn unwrap_or_str(opt: Option<impl AsRef<str>>, fallback: impl AsRef<str>) -> String {
    opt.map_or_else(|| fallback.as_ref().to_string(), |v| v.as_ref().to_string())
}

pub fn opt_str_eq(opt: Option<impl AsRef<str>>, rhs: impl AsRef<str>) -> bool {
    opt.is_some_and(|v| v.as_ref() == rhs.as_ref())
}

pub fn opt_str_ne(opt: Option<impl AsRef<str>>, rhs: impl AsRef<str>) -> bool {
    !opt_str_eq(opt, rhs)
}

/// Case-insensitive `Option<str>` equality with **zero heap allocations**.
pub fn opt_str_eq_ci(opt: Option<impl AsRef<str>>, rhs: impl AsRef<str>) -> bool {
    opt.is_some_and(|v| str_eq_ci(v, rhs))
}

pub fn opt_eq<T: PartialEq>(opt: Option<T>, rhs: T) -> bool {
    opt.is_some_and(|v| v == rhs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_reverse_and_case_insensitive_search() {
        let items = vec![
            "README.md".to_string(),
            "architecture.md".to_string(),
            "roadmap.md".to_string(),
        ];
        let filtered = filter(&items, |f| str_contains_ci(f, "ARCH"));
        assert_eq!(filtered, vec!["architecture.md".to_string()]);
        assert_eq!(len(&filtered), 1);
        assert!(!is_empty(&filtered));

        let rev = reverse(&items);
        assert_eq!(rev[0], "roadmap.md");
    }

    #[test]
    fn reduce_select_and_option_helpers() {
        let nums = vec![10usize, 20, 30];
        let sum = reduce(&nums, 0usize, |acc, n| acc + *n);
        assert_eq!(sum, 60);
        assert_eq!(select_str(true, "Unsaved", "Saved"), "Unsaved");
        assert!(opt_str_eq(get(["a".to_string()], 0), "a"));
        assert!(!opt_str_ne(Some("a"), "a"));
        assert!(opt_str_ne(Some("a"), "b"));
        assert!(opt_str_ne(None::<&str>, "a"));
        assert!(opt_str_eq_ci(Some("Stra\u{00DF}e"), "STRASSE"));
        assert!(!opt_str_eq_ci(None::<&str>, ""));
        assert!(opt_eq(Some(42), 42));
        assert!(!opt_eq(Some(42), 7));
        assert!(!opt_eq(None::<i32>, 0));
        assert_eq!(unwrap_or_str(None::<String>, "Direct"), "Direct");
        assert_eq!(num_fmt(14.0, "px"), "14px");
        assert_eq!(num_fmt(42.0, "%"), "42%");
        assert_eq!(num_fmt(1.5, "px"), "1.5px");
        assert_eq!(num_fmt(99.6, "%"), "99.6%");
        assert_eq!(unwrap_or(Some(3_i32), 0), 3);
        assert!(unwrap_or(None::<bool>, true));
        assert_eq!(unwrap_or(Some("ok".to_string()), "no".to_string()), "ok");
    }

    /// Deliberately NOT `Clone`: proves `filter_ref` and borrowing helpers need no `T: Clone`.
    #[derive(Debug, PartialEq)]
    struct Task {
        title: String,
        done: bool,
    }

    fn tasks() -> Vec<Task> {
        vec![
            Task {
                title: "Write spec".into(),
                done: true,
            },
            Task {
                title: "Ship".into(),
                done: false,
            },
            Task {
                title: "Review".into(),
                done: true,
            },
        ]
    }

    fn folded(s: &str) -> String {
        FoldedStrIter::new(s).collect()
    }

    #[test]
    fn filter_ref_and_borrowing_list_helpers_work_without_clone() {
        let list = tasks();
        let done = filter_ref(&list, |t| t.done);
        assert_eq!(done.len(), 2);
        assert!(std::ptr::eq(done[0], &list[0]));
        assert!(std::ptr::eq(done[1], &list[2]));
        assert_eq!(done[1].title, "Review");
        assert!(filter_ref(&list, |t| t.title.is_empty()).is_empty());

        assert_eq!(find_ref(&list, |t| !t.done), Some(&list[1]));
        assert_eq!(find_ref(&list, |t| t.title == "Missing"), None);
        assert_eq!(get_ref(&list, 2), Some(&list[2]));
        assert_eq!(get_ref(&list, 99), None);
        assert_eq!(first_ref(&list), Some(&list[0]));
        assert_eq!(last_ref(&list), Some(&list[2]));

        let empty: Vec<Task> = Vec::new();
        assert!(filter_ref(&empty, |_| true).is_empty());
        assert_eq!(first_ref(&empty), None);
        assert_eq!(last_ref(&empty), None);

        let nums = [10, 20, 30];
        assert_eq!(first(nums), Some(10));
        assert_eq!(last(nums), Some(30));
        assert_eq!(first::<i32>([]), None);
        assert_eq!(last::<i32>([]), None);
        assert_eq!(get_f64(nums, 1.0), Some(20));
        assert_eq!(get_f64(nums, 1.9), Some(20));
        assert_eq!(get_f64(nums, -1.0), None);
        assert_eq!(get_f64(nums, f64::NAN), None);
        assert_eq!(get_f64(nums, f64::INFINITY), None);
        assert_eq!(get_f64(nums, f64::NEG_INFINITY), None);
        assert_eq!(get_f64(nums, 1e30), None);
    }

    #[test]
    // `&slice` / `&vec_ref` are deliberate: they prove `&&[T]` / `&&Vec<T>` coerce.
    #[allow(clippy::needless_borrow)]
    fn filter_ref_coerces_every_borrowed_list_shape() {
        let v = vec![1_i32, 2, 3, 4];
        let slice: &[i32] = &v;
        let arr = [5_i32, 6, 7];
        let vec_ref: &Vec<i32> = &v;
        assert_eq!(filter_ref(&v, |n| n % 2 == 0), vec![&2, &4]);
        assert_eq!(filter_ref(slice, |n| *n > 2), vec![&3, &4]);
        assert_eq!(filter_ref(&slice, |n| *n > 3), vec![&4]);
        assert_eq!(filter_ref(&vec_ref, |n| *n == 1), vec![&1]);
        assert_eq!(filter_ref(&arr, |n| *n != 6), vec![&5, &7]);
        // Result of `filter_ref` is itself a valid list source for the other ops.
        let evens = filter_ref(&v, |n| n % 2 == 0);
        assert_eq!(len(&evens), 2);
        assert!(!is_empty(&evens));
        assert!(any(&evens, |n| **n == 4));
        assert_eq!(filter_ref(&evens, |n| **n > 2), vec![&&4]);
    }

    /// The returned references outlive the intermediate `&slice` / `&vec_ref`
    /// bindings: the result lifetime is the underlying storage's lifetime `'a`.
    #[allow(clippy::needless_lifetimes)]
    fn evens_from_slice<'a>(slice: &'a [i32]) -> Vec<&'a i32> {
        let reborrow = &slice;
        filter_ref(reborrow, |n| n % 2 == 0)
    }

    #[allow(clippy::needless_lifetimes, clippy::ptr_arg)]
    fn done_from_vec_ref<'a>(vec_ref: &'a Vec<Task>) -> Vec<&'a Task> {
        let nested = &vec_ref;
        filter_ref(nested, |t| t.done)
    }

    #[test]
    fn filter_ref_preserves_source_lifetime() {
        let v = vec![1, 2, 3, 4, 6];
        let evens = evens_from_slice(&v);
        assert_eq!(evens, vec![&2, &4, &6]);
        let list = tasks();
        let done = done_from_vec_ref(&list);
        assert_eq!(
            done.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["Write spec", "Review"]
        );
    }

    #[test]
    fn contains_ci_ascii_fast_path() {
        assert!(str_contains_ci("Architecture.MD", "arch"));
        assert!(str_contains_ci("Architecture.MD", "TURE.md"));
        assert!(str_contains_ci("abc", "ABC"));
        assert!(str_contains_ci(String::from("x"), ""));
        assert!(str_contains_ci("", ""));
        assert!(!str_contains_ci("", "a"));
        assert!(!str_contains_ci("ab", "abc"));
        assert!(!str_contains_ci("roadmap.md", "spec"));
        // `@` (0x40) and `` ` `` (0x60) must not be conflated with letters.
        assert!(!str_contains_ci("@", "`"));
        assert!(!str_contains_ci("[", "{"));
    }

    #[test]
    fn contains_ci_unicode_special_folds() {
        // German sharp s (both cases) expands to "ss" in either direction.
        assert!(str_contains_ci("Stra\u{00DF}e", "STRASSE"));
        assert!(str_contains_ci("STRASSE", "stra\u{00DF}e"));
        assert!(str_contains_ci("GRO\u{1E9E}", "gro\u{00DF}"));
        assert!(str_contains_ci("gro\u{00DF}", "GROSS"));
        // Matches starting in the middle of a multi-char expansion.
        assert!(str_contains_ci("a\u{00DF}b", "sb"));
        assert!(str_contains_ci("a\u{00DF}b", "as"));
        assert!(!str_contains_ci("a\u{00DF}b", "sss"));
        // Greek sigma forms.
        assert!(str_contains_ci(
            "\u{039F}\u{0394}\u{03A5}\u{03A3}\u{03A3}\u{0395}\u{03A5}\u{03A3}",
            "\u{03BF}\u{03B4}\u{03C5}\u{03C3}\u{03C3}\u{03B5}\u{03C5}\u{03C2}"
        ));
        assert!(str_contains_ci("\u{03C2}", "\u{03A3}"));
        assert!(str_contains_ci("\u{03C3}", "\u{03C2}"));
        // Long s, micro sign, Kelvin sign match plain ASCII / Greek.
        assert!(str_contains_ci("\u{017F}tate", "STATE"));
        assert!(str_contains_ci("state", "\u{017F}"));
        assert!(str_contains_ci("5 \u{00B5}m", "\u{039C}M"));
        assert!(str_contains_ci("300 \u{212A}", "300 k"));
        assert!(str_contains_ci("kelvin", "\u{212A}ELVIN"));
        // Dotted capital I lowercases to "i" + combining dot above.
        assert!(str_contains_ci("\u{0130}stanbul", "i\u{0307}stanbul"));
        assert!(!str_contains_ci("\u{0130}stanbul", "istanbul"));
        // Ligatures (including 3-char mid-expansion match).
        assert!(str_contains_ci("e\u{FB03}cient", "EFFICIENT"));
        assert!(str_contains_ci("e\u{FB03}cient", "FIC"));
        assert!(str_contains_ci("office", "o\u{FB03}ce"));
        assert!(str_contains_ci("\u{FB00}", "ff"));
        assert!(str_contains_ci("\u{FB06}op", "STOP"));
        assert!(str_contains_ci("\u{FB01}", "I"));
        // Dotted capital I combining dot preservation & Turkic dotless i non-fold.
        assert!(str_starts_with_ci("\u{0130}stanbul", "i\u{0307}"));
        assert!(!str_eq_ci("\u{0130}", "i"));
        assert!(!str_eq_ci("\u{0131}", "I"));
        // Cherokee, Cyrillic variants, Armenian ligatures, Georgian Mtavruli, Angstrom sign.
        assert!(str_eq_ci("\u{13A0}\u{13F5}", "\u{AB70}\u{13FD}"));
        assert!(str_eq_ci(
            "\u{1C80}\u{1C84}\u{1C88}",
            "\u{0412}\u{0422}\u{A64A}"
        ));
        assert!(str_eq_ci(
            "\u{0587}\u{FB13}",
            "\u{0535}\u{0552}\u{0544}\u{0546}"
        ));
        assert!(str_eq_ci("\u{1C90}\u{1CBF}", "\u{10D0}\u{10FF}"));
        assert!(str_eq_ci("\u{212B}", "\u{00C5}"));
        // Greek symbol variants.
        assert!(str_contains_ci(
            "\u{03D0}\u{03D1}\u{03D5}\u{03D6}\u{03F0}\u{03F1}\u{03F5}",
            "\u{0392}\u{0398}\u{03A6}\u{03A0}\u{039A}\u{03A1}\u{0395}"
        ));
        assert!(str_contains_ci("\u{1E9B}", "\u{1E60}"));
        assert!(str_contains_ci("\u{1FBE}", "\u{0399}"));
        assert!(str_contains_ci("\u{1F88}", "\u{1F00}\u{03B9}"));
        assert!(str_contains_ci("\u{1FB3}", "\u{1FBC}"));
        // Precomposed full foldings.
        assert!(str_contains_ci("\u{0149}", "\u{02BC}N"));
        assert!(str_contains_ci("\u{01F0}", "J\u{030C}"));
        assert!(str_contains_ci("\u{1E97}", "T\u{0308}"));
        assert!(str_contains_ci(
            "\u{1E98}\u{1E99}\u{1E9A}",
            "w\u{030A}y\u{030A}a\u{02BE}"
        ));
        assert!(str_contains_ci("\u{0390}", "\u{03B9}\u{0308}\u{0301}"));
        assert!(str_contains_ci("\u{03B0}", "\u{03C5}\u{0308}\u{0301}"));
    }

    #[test]
    fn contains_ci_unicode_general_scripts() {
        assert!(str_contains_ci("\u{00C9}COLE", "\u{00E9}cole"));
        assert!(str_contains_ci("Caf\u{00C9}", "caf\u{00E9}"));
        assert!(str_contains_ci(
            "\u{041F}\u{0420}\u{0418}\u{0412}\u{0415}\u{0422} \u{041C}\u{0418}\u{0420}",
            "\u{043C}\u{0438}\u{0440}"
        ));
        assert!(!str_contains_ci(
            "\u{041F}\u{0420}\u{0418}\u{0412}\u{0415}\u{0422}",
            "\u{043C}\u{0438}\u{0440}"
        ));
        assert!(str_contains_ci(
            "\u{4F60}\u{597D}\u{4E16}\u{754C}",
            "\u{4E16}\u{754C}"
        ));
        assert!(!str_contains_ci("\u{4F60}\u{597D}", "\u{4E16}"));
        assert!(str_contains_ci("Draki \u{1F680} UI", "\u{1F680} ui"));
        // ASCII needle against non-ASCII haystack and vice versa.
        assert!(str_contains_ci("na\u{00EF}ve DRAKI", "draki"));
        assert!(!str_contains_ci("abc", "\u{00E9}"));
    }

    #[test]
    fn eq_ne_starts_and_ends_with_ci_and_cs() {
        assert!(str_eq_ci("Draki", "dRAKI"));
        assert!(!str_ne_ci("Draki", "dRAKI"));
        assert!(!str_eq_ci("Draki", "Drak"));
        assert!(str_ne_ci("Draki", "Drak"));
        assert!(str_eq_ci("", ""));
        assert!(str_eq_ci("Stra\u{00DF}e", "STRASSE"));
        assert!(!str_ne_ci("Stra\u{00DF}e", "STRASSE"));
        assert!(str_eq_ci("\u{1E9E}", "ss"));
        assert!(!str_eq_ci("\u{00DF}", "s"));
        assert!(str_eq_ci("\u{03A3}\u{03C2}", "\u{03C3}\u{03C3}"));
        assert!(str_eq_ci("\u{212A}", "k"));
        assert!(str_eq_ci("\u{FB03}", "FFI"));
        assert!(str_eq_ci(
            "\u{0416}\u{0443}\u{043A}",
            "\u{0436}\u{0423}\u{041A}"
        ));
        assert!(!str_eq_ci("\u{4F60}", "\u{597D}"));

        // Case-sensitive starts_with / ends_with
        assert!(str_starts_with("README.md", "README"));
        assert!(!str_starts_with("README.md", "readme"));
        assert!(str_starts_with("", ""));
        assert!(str_ends_with("README.md", ".md"));
        assert!(!str_ends_with("README.md", ".MD"));
        assert!(str_ends_with("你好🚀", "🚀"));
        assert!(str_ends_with("", ""));

        // Case-insensitive starts_with_ci
        assert!(str_starts_with_ci("README.md", "read"));
        assert!(str_starts_with_ci("README.md", ""));
        assert!(!str_starts_with_ci("RE", "read"));
        assert!(!str_starts_with_ci("xREADME", "read"));
        assert!(str_starts_with_ci("\u{00DF}tart", "SS"));
        assert!(str_starts_with_ci("\u{00DF}tart", "s"));
        assert!(str_starts_with_ci("STRASSE", "stra\u{00DF}"));
        assert!(!str_starts_with_ci("STRAS", "stra\u{00DF}e"));
        assert!(str_starts_with_ci("\u{0130}zmir", "i"));
        assert!(str_starts_with_ci("\u{4F60}\u{597D}", "\u{4F60}"));

        // Case-insensitive ends_with_ci (ASCII + Unicode expansion + mid-expansion boundary)
        assert!(str_ends_with_ci("README.MD", ".md"));
        assert!(str_ends_with_ci("README.md", ""));
        assert!(!str_ends_with_ci("md", ".md"));
        assert!(str_ends_with_ci("GRO\u{1E9E}", "ss"));
        assert!(str_ends_with_ci("gro\u{00DF}", "S"));
        assert!(str_ends_with_ci("GROSS", "gro\u{00DF}"));
        assert!(!str_ends_with_ci("GROS", "gro\u{00DF}"));
        assert!(str_ends_with_ci("o\u{FB03}", "FI"));
        assert!(str_ends_with_ci("\u{4F60}\u{597D}", "\u{597D}"));
        assert!(!str_ends_with_ci("", "\u{00DF}"));

        // Empty haystack / needle boundaries with non-ASCII inputs.
        assert!(str_contains_ci("Stra\u{00DF}e", ""));
        assert!(!str_contains_ci("", "\u{00DF}"));
        assert!(str_starts_with_ci("Stra\u{00DF}e", ""));
        assert!(!str_starts_with_ci("", "\u{00DF}"));
        assert!(!str_eq_ci("", "\u{00DF}"));
        assert!(!str_eq_ci("\u{00DF}", ""));
        // Prefix-length asymmetry on Unicode folds.
        assert!(!str_eq_ci("Stra\u{00DF}e", "STRASS"));
        assert!(!str_eq_ci("STRASS", "Stra\u{00DF}e"));
        // Backtracking inside FoldPending::Lower (`\u{0130}` -> "i\u{0307}") and repeated partial prefix.
        assert!(str_contains_ci("a\u{0130}b", "\u{0307}b"));
        assert!(str_contains_ci("\u{00DF}\u{00DF}a", "sssa"));
        assert!(!str_contains_ci("\u{00DF}", "sss"));
        // U+1DF95 special_fold entry.
        assert!(str_eq_ci("\u{1DF95}", "SS"));
    }

    #[test]
    fn folded_iter_expansions_and_clone_probe() {
        assert_eq!(
            folded("A\u{00DF}\u{1E9E}\u{03C2}\u{017F}\u{00B5}"),
            "ass\u{0073}s\u{03C3}s\u{03BC}"
        );
        assert_eq!(folded("\u{0130}"), "i\u{0307}");
        assert_eq!(folded("\u{FB03}\u{FB05}"), "ffist");
        assert_eq!(folded("\u{1FAF}"), "\u{1F67}\u{03B9}");
        let mut it = FoldedStrIter::new("\u{00DF}x");
        assert_eq!(it.next(), Some('s'));
        let probe = it.clone();
        assert_eq!(probe.collect::<String>(), "sx");
        assert_eq!(it.collect::<String>(), "sx");
    }

    /// Every char must fold identically to its own upper- and lowercase forms,
    /// which is what makes case-insensitive matching symmetric.
    #[test]
    fn folding_is_case_consistent_for_all_chars() {
        // Turkic dotless i: CaseFolding only maps it under the `T` status.
        const EXCLUDED: &[char] = &['\u{0131}'];
        let mut buf = [0u8; 4];
        let mut mismatches = Vec::new();
        for c in (0..=0x10FFFF_u32).filter_map(char::from_u32) {
            if EXCLUDED.contains(&c) {
                continue;
            }
            let s: &str = c.encode_utf8(&mut buf);
            let base = folded(s);
            let upper: String = c.to_uppercase().collect();
            let lower: String = c.to_lowercase().collect();
            if folded(&upper) != base || folded(&lower) != base {
                mismatches.push(format!("U+{:04X}", c as u32));
            }
        }
        assert!(
            mismatches.is_empty(),
            "case-inconsistent folds: {mismatches:?}"
        );
    }

    #[test]
    fn numeric_arithmetic_zero_divisor_and_nan_safety() {
        assert_eq!(num_add(3.5, 2.5), 6.0);
        assert_eq!(num_add(-4.0, 1.5), -2.5);
        assert_eq!(num_sub(10.0, 3.5), 6.5);
        assert_eq!(num_mul(4.0, -2.5), -10.0);
        assert_eq!(num_div(15.0, 4.0), 3.75);
        assert_eq!(num_div(15.0, 0.0), 0.0);
        assert_eq!(num_div(-15.0, -0.0), 0.0);
        assert_eq!(num_div(f64::NAN, 0.0), 0.0);
        assert!(num_div(1.0, f64::NAN).is_nan());
        assert_eq!(num_rem(10.0, 3.0), 1.0);
        assert_eq!(num_rem(10.0, 0.0), 0.0);
        assert_eq!(num_rem(10.0, -0.0), 0.0);
        assert!(num_rem(10.0, f64::NAN).is_nan());

        assert_eq!(num_neg(4.5), -4.5);
        assert_eq!(num_abs(-4.5), 4.5);
        assert!(num_abs(f64::NAN).is_nan());

        assert_eq!(num_min(3.0, 7.0), 3.0);
        assert!(num_min(-0.0, 0.0).is_sign_negative());
        assert!(num_min(f64::NAN, 3.0).is_nan());
        assert!(num_min(3.0, f64::NAN).is_nan());

        assert_eq!(num_max(3.0, 7.0), 7.0);
        assert!(num_max(-0.0, 0.0).is_sign_positive());
        assert!(num_max(f64::NAN, 3.0).is_nan());
        assert!(num_max(3.0, f64::NAN).is_nan());

        // `num_clamp` never panics even on inverted bounds or `NaN` arguments.
        assert_eq!(num_clamp(5.0, 0.0, 10.0), 5.0);
        assert_eq!(num_clamp(-2.0, 0.0, 10.0), 0.0);
        assert_eq!(num_clamp(25.0, 0.0, 10.0), 10.0);
        assert_eq!(num_clamp(25.0, 10.0, 0.0), 10.0);
        assert!(num_clamp(f64::NAN, 0.0, 10.0).is_nan());
        assert!(num_clamp(5.0, f64::NAN, 10.0).is_nan());
        assert!(num_clamp(5.0, 0.0, f64::NAN).is_nan());

        assert_eq!(num_floor(2.9), 2.0);
        assert_eq!(num_ceil(2.1), 3.0);
        assert_eq!(num_round(2.5), 3.0);
        assert!(num_round(f64::NAN).is_nan());
    }
}
