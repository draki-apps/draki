//! Proves the case-insensitive string operators perform **zero heap
//! allocations** (ASCII and Unicode, match and miss) using a counting global
//! allocator, and that `filter_ref` borrows non-`Clone` elements.
//!
//! The counter is thread-local so allocations made concurrently by the test
//! harness (or other test threads) never pollute a measurement.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use draki_ops::{
    filter_ref, num_fmt, opt_str_eq_ci, str_contains_ci, str_ends_with_ci, str_eq_ci, str_len,
    str_ne_ci, str_starts_with_ci,
};

struct CountingAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

fn bump() {
    // `try_with` so allocations during thread-local teardown never panic.
    let _ = ALLOCS.try_with(|n| n.set(n.get() + 1));
}

// SAFETY: every method forwards verbatim to `System`, which upholds the
// `GlobalAlloc` contract; the extra bookkeeping touches only a `const`
// initialised thread-local `Cell` and never allocates.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded with the caller's layout contract unchanged.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        // SAFETY: forwarded with the caller's layout contract unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        // SAFETY: `ptr`/`layout` came from this allocator, i.e. from `System`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` came from this allocator, i.e. from `System`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

fn allocs_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = ALLOCS.with(Cell::get);
    let out = std::hint::black_box(f());
    let after = ALLOCS.with(Cell::get);
    (out, after - before)
}

/// `(haystack, needle, expected)` triples spanning every code path.
const CONTAINS_CASES: &[(&str, &str, bool)] = &[
    // ASCII fast path
    ("Architecture.MD", "arch", true),
    ("Architecture.MD", "TURE.MD", true),
    ("roadmap.md", "spec", false),
    ("anything", "", true),
    ("ab", "abc", false),
    // Unicode folding path
    ("Stra\u{00DF}e", "STRASSE", true),
    ("STRASSE", "stra\u{00DF}e", true),
    ("a\u{00DF}b", "sb", true),
    ("a\u{00DF}b", "sss", false),
    ("GRO\u{1E9E}", "gro\u{00DF}", true),
    ("\u{03A3}\u{03A3}", "\u{03C3}\u{03C2}", true),
    ("\u{0130}stanbul", "i\u{0307}stanbul", true),
    ("\u{0130}stanbul", "istanbul", false),
    ("\u{017F}tate", "STATE", true),
    ("5 \u{00B5}m", "\u{039C}M", true),
    ("300 \u{212A}", "300 k", true),
    ("e\u{FB03}cient", "EFFICIENT", true),
    (
        "\u{041F}\u{0420}\u{0418}\u{0412}\u{0415}\u{0422} \u{041C}\u{0418}\u{0420}",
        "\u{043C}\u{0438}\u{0440}",
        true,
    ),
    (
        "\u{041F}\u{0420}\u{0418}\u{0412}\u{0415}\u{0422}",
        "\u{043C}\u{0438}\u{0440}",
        false,
    ),
    ("\u{4F60}\u{597D}\u{4E16}\u{754C}", "\u{4E16}\u{754C}", true),
    ("\u{4F60}\u{597D}", "\u{4E16}", false),
    ("na\u{00EF}ve DRAKI", "draki", true),
];

#[test]
fn str_contains_ci_never_allocates() {
    for &(hay, needle, expected) in CONTAINS_CASES {
        let (got, allocs) = allocs_during(|| {
            str_contains_ci(std::hint::black_box(hay), std::hint::black_box(needle))
        });
        assert_eq!(got, expected, "str_contains_ci({hay:?}, {needle:?})");
        assert_eq!(
            allocs, 0,
            "str_contains_ci({hay:?}, {needle:?}) allocated {allocs}x"
        );
    }
}

#[test]
fn str_eq_ci_and_ne_ci_and_opt_str_eq_ci_never_allocate() {
    let cases: &[(&str, &str, bool)] = &[
        ("Draki", "dRAKI", true),
        ("Draki", "Drak", false),
        ("", "", true),
        ("Stra\u{00DF}e", "STRASSE", true),
        ("\u{00DF}", "s", false),
        ("\u{03A3}\u{03C2}", "\u{03C3}\u{03C3}", true),
        ("\u{212A}", "k", true),
        ("\u{FB03}", "FFI", true),
        ("\u{0416}\u{0443}\u{043A}", "\u{0436}\u{0423}\u{041A}", true),
        ("\u{4F60}", "\u{597D}", false),
    ];
    for &(a, b, expected) in cases {
        let (got, allocs) =
            allocs_during(|| str_eq_ci(std::hint::black_box(a), std::hint::black_box(b)));
        assert_eq!(got, expected, "str_eq_ci({a:?}, {b:?})");
        assert_eq!(allocs, 0, "str_eq_ci({a:?}, {b:?}) allocated {allocs}x");

        let (got_ne, allocs_ne) =
            allocs_during(|| str_ne_ci(std::hint::black_box(a), std::hint::black_box(b)));
        assert_eq!(got_ne, !expected, "str_ne_ci({a:?}, {b:?})");
        assert_eq!(
            allocs_ne, 0,
            "str_ne_ci({a:?}, {b:?}) allocated {allocs_ne}x"
        );

        let (got_opt, allocs_opt) =
            allocs_during(|| opt_str_eq_ci(std::hint::black_box(Some(a)), std::hint::black_box(b)));
        assert_eq!(got_opt, expected, "opt_str_eq_ci(Some({a:?}), {b:?})");
        assert_eq!(
            allocs_opt, 0,
            "opt_str_eq_ci(Some({a:?}), {b:?}) allocated {allocs_opt}x"
        );
    }
}

#[test]
fn str_starts_with_ci_and_ends_with_ci_never_allocate() {
    let prefix_cases: &[(&str, &str, bool)] = &[
        ("README.md", "read", true),
        ("README.md", "", true),
        ("xREADME", "read", false),
        ("RE", "read", false),
        ("\u{00DF}tart", "SS", true),
        ("STRASSE", "stra\u{00DF}", true),
        ("STRAS", "stra\u{00DF}e", false),
        ("\u{0130}zmir", "i", true),
        ("\u{4F60}\u{597D}", "\u{4F60}", true),
        ("\u{4F60}\u{597D}", "\u{597D}", false),
    ];
    for &(hay, prefix, expected) in prefix_cases {
        let (got, allocs) = allocs_during(|| {
            str_starts_with_ci(std::hint::black_box(hay), std::hint::black_box(prefix))
        });
        assert_eq!(got, expected, "str_starts_with_ci({hay:?}, {prefix:?})");
        assert_eq!(
            allocs, 0,
            "str_starts_with_ci({hay:?}, {prefix:?}) allocated {allocs}x"
        );
    }

    let suffix_cases: &[(&str, &str, bool)] = &[
        ("README.MD", ".md", true),
        ("README.md", "", true),
        ("md", ".md", false),
        ("GRO\u{1E9E}", "ss", true),
        ("gro\u{00DF}", "S", true),
        ("GROSS", "gro\u{00DF}", true),
        ("GROS", "gro\u{00DF}", false),
        ("o\u{FB03}", "FI", true),
        ("\u{4F60}\u{597D}", "\u{597D}", true),
        ("", "\u{00DF}", false),
    ];
    for &(hay, suffix, expected) in suffix_cases {
        let (got, allocs) = allocs_during(|| {
            str_ends_with_ci(std::hint::black_box(hay), std::hint::black_box(suffix))
        });
        assert_eq!(got, expected, "str_ends_with_ci({hay:?}, {suffix:?})");
        assert_eq!(
            allocs, 0,
            "str_ends_with_ci({hay:?}, {suffix:?}) allocated {allocs}x"
        );
    }
}

#[test]
fn owned_string_arguments_do_not_add_allocations() {
    let hay = String::from("Stra\u{00DF}e Nummer 5");
    let same_ci = String::from("STRASSE NUMMER 5");
    let needle = String::from("STRASSE");
    let (got_ref, allocs_ref) = allocs_during(|| {
        let h = std::hint::black_box(&hay);
        let s = std::hint::black_box(&same_ci);
        let n = std::hint::black_box(&needle);
        str_contains_ci(h, n) && str_eq_ci(h, s) && str_starts_with_ci(h, n)
    });
    assert!(got_ref);
    assert_eq!(allocs_ref, 0);

    // Also exercise by-value owned `String` arguments (`impl AsRef<str>`).
    let (got_owned, allocs_owned) =
        allocs_during(|| str_eq_ci(std::hint::black_box(hay), std::hint::black_box(same_ci)));
    assert!(got_owned);
    assert_eq!(allocs_owned, 0);
}

#[test]
fn allocation_counter_detects_heap_use() {
    // Sanity check: the counter really observes allocations on this thread.
    let (s, allocs) = allocs_during(|| "Stra\u{00DF}e".to_lowercase());
    assert_eq!(s, "stra\u{00DF}e");
    assert!(allocs >= 1);
}

/// Deliberately NOT `Clone`.
#[derive(Debug)]
struct Row {
    title: String,
    done: bool,
}

#[test]
fn filter_ref_borrows_non_clone_rows() {
    let rows = vec![
        Row {
            title: "a".into(),
            done: true,
        },
        Row {
            title: "b".into(),
            done: false,
        },
        Row {
            title: "c".into(),
            done: true,
        },
    ];
    let done = filter_ref(&rows, |r| r.done);
    assert_eq!(done.len(), 2);
    assert!(std::ptr::eq(done[0], &rows[0]));
    assert!(std::ptr::eq(done[1], &rows[2]));
    assert_eq!(
        done.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
        ["a", "c"]
    );
    // Return the `Vec<&Row>` through `black_box` so `--release` cannot elide it.
    // Only the single `Vec` backing buffer is allocated; `Row` is not `Clone`.
    let (done_measured, allocs) =
        allocs_during(|| filter_ref(std::hint::black_box(rows.as_slice()), |r| r.done));
    assert_eq!(done_measured.len(), 2);
    assert_eq!(allocs, 1);
    drop(done_measured);

    // Empty result must perform zero allocations.
    let (none_matched, zero_allocs) =
        allocs_during(|| filter_ref(std::hint::black_box(rows.as_slice()), |_| false));
    assert!(none_matched.is_empty());
    assert_eq!(zero_allocs, 0);
}

#[test]
fn str_len_never_allocates_on_ascii_or_unicode() {
    let long_ascii = "a".repeat(1024);
    let cases: &[(&str, usize)] = &[
        ("", 0),
        ("draki", 5),
        ("Architecture.MD", 15),
        (long_ascii.as_str(), 1024),
        ("Stra\u{00DF}e", 6),
        ("i\u{0307}stanbul", 9),
        ("\u{4F60}\u{597D}\u{1F680}", 3),
        ("Draki \u{1F680} UI", 10),
    ];

    for &(input, expected) in cases {
        let (got, allocs) = allocs_during(|| str_len(std::hint::black_box(input)));
        assert_eq!(got, expected, "str_len({input:?})");
        assert_eq!(allocs, 0, "str_len({input:?}) allocated {allocs}x");
    }

    let owned = String::from("Caf\u{00E9} \u{1F680}");
    let (got_ref, allocs_ref) = allocs_during(|| str_len(std::hint::black_box(&owned)));
    assert_eq!(got_ref, 6);
    assert_eq!(allocs_ref, 0);

    let (got_val, allocs_val) = allocs_during(|| str_len(std::hint::black_box(owned)));
    assert_eq!(got_val, 6);
    assert_eq!(allocs_val, 0);
}

#[test]
fn num_fmt_allocates_at_most_once_for_int_frac_and_specials() {
    let cases: &[(f32, &str, &str)] = &[
        (0.0, "px", "0px"),
        (-0.0, "px", "0px"),
        (-0.00004, "px", "0px"),
        (-0.00012, "px", "-0.0001px"),
        (14.0, "px", "14px"),
        (42.00004, "%", "42%"),
        (-128.0, "ms", "-128ms"),
        (1.5, "px", "1.5px"),
        (99.65, "%", "99.65%"),
        (0.125, "rem", "0.125rem"),
        (-std::f32::consts::PI, "rad", "-3.1416rad"),
        (10.0002, "", "10.0002"),
        (1_125_899_906_842_624.0, "px", "1125899906842624px"),
        (-18_446_744_073_709_551_616.0, "", "-18446744073709551616"),
        (f32::NAN, "px", "NaNpx"),
        (f32::INFINITY, "%", "inf%"),
        (f32::NEG_INFINITY, "s", "-infs"),
    ];

    for &(val, suffix, expected) in cases {
        let (formatted, allocs) =
            allocs_during(|| num_fmt(std::hint::black_box(val), std::hint::black_box(suffix)));
        assert_eq!(formatted, expected, "num_fmt({val:?}, {suffix:?})");
        assert_eq!(
            allocs, 1,
            "num_fmt({val:?}, {suffix:?}) allocated {allocs}x (expected 1)"
        );
    }

    for extreme in [f32::MAX, f32::MIN] {
        let (formatted, allocs) =
            allocs_during(|| num_fmt(std::hint::black_box(extreme), std::hint::black_box("px")));
        assert!(
            formatted.ends_with("px") && !formatted.contains('.') && formatted.len() >= 41,
            "unexpected extreme format: {formatted}"
        );
        assert_eq!(
            allocs, 1,
            "num_fmt({extreme:e}, \"px\") allocated {allocs}x (expected 1)"
        );
    }
}
