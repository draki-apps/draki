//! Pure, borrow-friendly derivation operators for Draki frontend expressions.
//!
//! Every operator accepts references/owned values uniformly via `AsRef<str>` /
//! `AsRef<[T]>` so `@draki/iced-core` can emit 1-to-1 calls with zero
//! type-coercion guesswork.

use std::fmt::Display;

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

pub fn str_contains_ci(haystack: impl AsRef<str>, needle: impl AsRef<str>) -> bool {
    let n = needle.as_ref();
    if n.is_empty() {
        return true;
    }
    haystack.as_ref().to_lowercase().contains(&n.to_lowercase())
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
    s.as_ref().chars().count()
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
    format!("{}{suffix}", format_num_fmt_value(val))
}

fn format_num_fmt_value(val: f32) -> String {
    if val.is_finite() {
        let nearest = val.round();
        if (val - nearest).abs() <= 1e-4 && nearest.abs() < 1.0e15 {
            return format!("{}", nearest as i64);
        }
        let mut text = format!("{val:.4}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        return text;
    }
    format!("{val}")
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

pub fn map<T, U>(list: impl AsRef<[T]>, f: impl Fn(&T) -> U) -> Vec<U> {
    list.as_ref().iter().map(f).collect()
}

pub fn reduce<T, A>(list: impl AsRef<[T]>, init: A, f: impl Fn(A, &T) -> A) -> A {
    list.as_ref().iter().fold(init, f)
}

pub fn find<T: Clone>(list: impl AsRef<[T]>, pred: impl Fn(&T) -> bool) -> Option<T> {
    list.as_ref().iter().find(|item| pred(item)).cloned()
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
    opt.map_or_else(
        || fallback.as_ref().to_string(),
        |v| v.as_ref().to_string(),
    )
}

pub fn opt_str_eq(opt: Option<impl AsRef<str>>, rhs: impl AsRef<str>) -> bool {
    opt.is_some_and(|v| v.as_ref() == rhs.as_ref())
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
        assert_eq!(unwrap_or_str(None::<String>, "Direct"), "Direct");
        assert_eq!(num_fmt(14.0, "px"), "14px");
        assert_eq!(num_fmt(42.0, "%"), "42%");
        assert_eq!(num_fmt(1.5, "px"), "1.5px");
        assert_eq!(num_fmt(99.6, "%"), "99.6%");
        assert_eq!(unwrap_or(Some(3_i32), 0), 3);
        assert!(unwrap_or(None::<bool>, true));
        assert_eq!(unwrap_or(Some("ok".to_string()), "no".to_string()), "ok");
    }

    #[test]
    fn numeric_arithmetic_and_zero_divisor_guards() {
        assert_eq!(num_add(3.5, 2.5), 6.0);
        assert_eq!(num_add(-4.0, 1.5), -2.5);
        assert_eq!(num_sub(10.0, 3.5), 6.5);
        assert_eq!(num_mul(4.0, -2.5), -10.0);
        assert_eq!(num_div(15.0, 4.0), 3.75);
        assert_eq!(num_div(15.0, 0.0), 0.0);
        assert_eq!(num_div(-15.0, -0.0), 0.0);
        assert_eq!(num_rem(10.0, 3.0), 1.0);
        assert_eq!(num_rem(10.0, 0.0), 0.0);
        assert_eq!(num_rem(10.0, -0.0), 0.0);
    }
}
