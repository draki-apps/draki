//! Executable Gherkin BDD runner for `draki-ops` (`@ops` scenarios in
//! `tests/bdd/specs/core_contract_and_ops.feature`).

use draki_bdd_harness::{Step, parse_feature_file, resolve_workspace_file, run_feature_with_tag};
use draki_ops::{
    all, and, any, count, filter, find, get, is_empty, is_none, is_some, len, map, not, num_eq,
    num_fmt, num_gt, num_gte, num_lt, num_lte, num_ne, opt_str_eq, or, reduce, reverse, select,
    select_str, str_concat, str_contains, str_contains_ci, str_eq, str_fmt, str_is_empty, str_len,
    str_ne, str_to_lower, str_to_upper, str_trim, unwrap_or_str,
};

struct StringOpsOutputs {
    eq_same: bool,
    eq_diff_case: bool,
    ne_diff: bool,
    ne_same: bool,
    contains_match: bool,
    contains_diff_case: bool,
    contains_ci_match: bool,
    contains_ci_empty: bool,
    contains_ci_miss: bool,
    lower: String,
    upper: String,
    trimmed: String,
    empty_true: bool,
    empty_false: bool,
    len_ascii: usize,
    len_unicode: usize,
    concat: String,
    formatted: String,
    num_px: String,
    num_pct: String,
}

struct BoolNumOpsOutputs {
    not_true: bool,
    not_false: bool,
    and_tt: bool,
    and_tf: bool,
    or_ft: bool,
    or_ff: bool,
    sel_str_true: String,
    sel_str_false: String,
    sel_num_true: i32,
    sel_num_false: i32,
    eq_same: bool,
    eq_diff: bool,
    ne_diff: bool,
    ne_same: bool,
    gt_true: bool,
    gt_eq: bool,
    gte_eq: bool,
    gte_gt: bool,
    gte_lt: bool,
    lt_true: bool,
    lt_eq: bool,
    lte_eq: bool,
    lte_lt: bool,
    lte_gt: bool,
}

struct CollectionOpsOutputs {
    filtered: Vec<String>,
    lengths: Vec<usize>,
    total_chars: usize,
    found_road: Option<String>,
    found_missing: Option<String>,
    any_readme: bool,
    any_nope: bool,
    all_md: bool,
    all_road: bool,
    count_r: usize,
    reversed: Vec<String>,
    item_len: usize,
    non_empty: bool,
    empty_slice: bool,
    get_one: Option<String>,
    get_oob: Option<String>,
}

struct OptionOpsOutputs {
    some_is_some: bool,
    some_is_none: bool,
    none_is_none: bool,
    none_is_some: bool,
    unwrap_some: String,
    unwrap_none: String,
    eq_some_match: bool,
    eq_some_miss: bool,
    eq_none: bool,
}

#[derive(Default)]
struct OpsWorld {
    str_outputs: Option<StringOpsOutputs>,
    bool_num_outputs: Option<BoolNumOpsOutputs>,
    items: Vec<String>,
    collection_outputs: Option<CollectionOpsOutputs>,
    some_val: Option<String>,
    none_val: Option<String>,
    opt_outputs: Option<OptionOpsOutputs>,
}

impl OpsWorld {
    fn execute(&mut self, step: &Step) {
        match step.text.as_str() {
            "string operands for draki_ops string evaluation" => {
                self.str_outputs = None;
            }
            "string comparison, search, transformation, and formatting operators are executed" => {
                self.str_outputs = Some(StringOpsOutputs {
                    eq_same: str_eq("draki", String::from("draki")),
                    eq_diff_case: str_eq("draki", "DRAKI"),
                    ne_diff: str_ne("alpha", "beta"),
                    ne_same: str_ne("same", "same"),
                    contains_match: str_contains("hello world", "world"),
                    contains_diff_case: str_contains("hello world", "WORLD"),
                    contains_ci_match: str_contains_ci("Architecture.MD", "arch"),
                    contains_ci_empty: str_contains_ci("anything", ""),
                    contains_ci_miss: str_contains_ci("roadmap.md", "spec"),
                    lower: str_to_lower("Draki UI"),
                    upper: str_to_upper("Draki UI"),
                    trimmed: str_trim("  \t padded \n "),
                    empty_true: str_is_empty(""),
                    empty_false: str_is_empty("x"),
                    len_ascii: str_len("draki"),
                    len_unicode: str_len("你好🚀"),
                    concat: str_concat("draki-", "ops"),
                    formatted: str_fmt("Count: ", 42usize, " items"),
                    num_px: num_fmt(14.0, "px"),
                    num_pct: num_fmt(99.6, "%"),
                });
            }
            "str_eq, str_ne, str_contains, str_contains_ci, str_to_lower, str_to_upper, str_trim, str_is_empty, str_len, str_concat, str_fmt, and num_fmt return exact results" =>
            {
                let out = self.str_outputs.as_ref().expect("string ops executed");
                assert!(out.eq_same);
                assert!(!out.eq_diff_case);
                assert!(out.ne_diff);
                assert!(!out.ne_same);

                assert!(out.contains_match);
                assert!(!out.contains_diff_case);

                assert!(out.contains_ci_match);
                assert!(out.contains_ci_empty);
                assert!(!out.contains_ci_miss);

                assert_eq!(out.lower, "draki ui");
                assert_eq!(out.upper, "DRAKI UI");
                assert_eq!(out.trimmed, "padded");
                assert!(out.empty_true);
                assert!(!out.empty_false);
                // `str_len` counts Unicode scalar values (`chars().count()`), not bytes.
                assert_eq!(out.len_ascii, 5);
                assert_eq!(out.len_unicode, 3);
                assert_eq!(out.concat, "draki-ops");
                assert_eq!(out.formatted, "Count: 42 items");
                assert_eq!(out.num_px, "14px");
                assert_eq!(out.num_pct, "99.6%");
            }
            "boolean and floating-point operands for draki_ops evaluation" => {
                self.bool_num_outputs = None;
            }
            "boolean logic, conditional selection, and numeric comparison operators are executed" =>
            {
                self.bool_num_outputs = Some(BoolNumOpsOutputs {
                    not_true: not(true),
                    not_false: not(false),
                    and_tt: and(true, true),
                    and_tf: and(true, false),
                    or_ft: or(false, true),
                    or_ff: or(false, false),
                    sel_str_true: select_str(true, "Unsaved", "Saved"),
                    sel_str_false: select_str(false, "Unsaved", "Saved"),
                    sel_num_true: select(true, 10i32, 20i32),
                    sel_num_false: select(false, 10i32, 20i32),
                    eq_same: num_eq(3.5, 3.5),
                    eq_diff: num_eq(3.5, 4.0),
                    ne_diff: num_ne(3.5, 4.0),
                    ne_same: num_ne(3.5, 3.5),
                    gt_true: num_gt(5.0, 4.9),
                    gt_eq: num_gt(5.0, 5.0),
                    gte_eq: num_gte(5.0, 5.0),
                    gte_gt: num_gte(5.1, 5.0),
                    gte_lt: num_gte(4.9, 5.0),
                    lt_true: num_lt(-2.0, -1.0),
                    lt_eq: num_lt(-1.0, -1.0),
                    lte_eq: num_lte(-1.0, -1.0),
                    lte_lt: num_lte(-2.0, -1.0),
                    lte_gt: num_lte(0.0, -1.0),
                });
            }
            "not, and, or, select_str, select, num_eq, num_ne, num_gt, num_gte, num_lt, and num_lte match expected values" =>
            {
                let out = self
                    .bool_num_outputs
                    .as_ref()
                    .expect("boolean/numeric ops executed");
                assert!(!out.not_true);
                assert!(out.not_false);
                assert!(out.and_tt);
                assert!(!out.and_tf);
                assert!(out.or_ft);
                assert!(!out.or_ff);

                assert_eq!(out.sel_str_true, "Unsaved");
                assert_eq!(out.sel_str_false, "Saved");
                assert_eq!(out.sel_num_true, 10);
                assert_eq!(out.sel_num_false, 20);

                assert!(out.eq_same);
                assert!(!out.eq_diff);
                assert!(out.ne_diff);
                assert!(!out.ne_same);
                assert!(out.gt_true);
                assert!(!out.gt_eq);
                assert!(out.gte_eq);
                assert!(out.gte_gt);
                assert!(!out.gte_lt);
                assert!(out.lt_true);
                assert!(!out.lt_eq);
                assert!(out.lte_eq);
                assert!(out.lte_lt);
                assert!(!out.lte_gt);
            }
            "a collection of items for draki_ops collection evaluation:" => {
                self.items = step.table_column("item");
                assert_eq!(self.items.len(), 3);
                self.collection_outputs = None;
            }
            "collection derivation operators are executed" => {
                let lengths = map(&self.items, |s| str_len(s));
                let total_chars = reduce(&lengths, 0usize, |acc, n| acc + *n);
                self.collection_outputs = Some(CollectionOpsOutputs {
                    filtered: filter(&self.items, |s| str_contains_ci(s, "arch")),
                    lengths,
                    total_chars,
                    found_road: find(&self.items, |s| str_contains(s, "road")),
                    found_missing: find(&self.items, |s| str_eq(s, "missing")),
                    any_readme: any(&self.items, |s| str_contains(s, "README")),
                    any_nope: any(&self.items, |s| str_contains(s, "nope")),
                    all_md: all(&self.items, |s| str_contains(s, ".md")),
                    all_road: all(&self.items, |s| str_contains(s, "road")),
                    count_r: count(&self.items, |s| str_contains_ci(s, "r")),
                    reversed: reverse(&self.items),
                    item_len: len(&self.items),
                    non_empty: is_empty(&self.items),
                    empty_slice: is_empty::<String>([]),
                    get_one: get(&self.items, 1),
                    get_oob: get(&self.items, 99),
                });
            }
            "filter, map, reduce, find, any, all, count, reverse, len, is_empty, and get produce exact derived values" =>
            {
                let out = self
                    .collection_outputs
                    .as_ref()
                    .expect("collection ops executed");
                assert_eq!(out.filtered, vec!["architecture.md".to_string()]);
                assert_eq!(out.lengths, vec![9, 15, 10]);
                assert_eq!(out.total_chars, 34);
                assert_eq!(out.found_road.as_deref(), Some("roadmap.md"));
                assert_eq!(out.found_missing, None);
                assert!(out.any_readme);
                assert!(!out.any_nope);
                assert!(out.all_md);
                assert!(!out.all_road);
                assert_eq!(out.count_r, 3);
                assert_eq!(
                    out.reversed,
                    vec![
                        "roadmap.md".to_string(),
                        "architecture.md".to_string(),
                        "README.md".to_string(),
                    ]
                );
                assert_eq!(out.item_len, 3);
                assert!(!out.non_empty);
                assert!(out.empty_slice);
                assert_eq!(out.get_one.as_deref(), Some("architecture.md"));
                assert_eq!(out.get_oob, None);
            }
            "present and absent Option<String> values" => {
                self.some_val = Some("active".to_string());
                self.none_val = None;
                self.opt_outputs = None;
            }
            "is_some, is_none, unwrap_or_str, and opt_str_eq are evaluated" => {
                self.opt_outputs = Some(OptionOpsOutputs {
                    some_is_some: is_some(&self.some_val),
                    some_is_none: is_none(&self.some_val),
                    none_is_none: is_none(&self.none_val),
                    none_is_some: is_some(&self.none_val),
                    unwrap_some: unwrap_or_str(self.some_val.as_deref(), "fallback"),
                    unwrap_none: unwrap_or_str(self.none_val.as_deref(), "fallback"),
                    eq_some_match: opt_str_eq(self.some_val.as_deref(), "active"),
                    eq_some_miss: opt_str_eq(self.some_val.as_deref(), "inactive"),
                    eq_none: opt_str_eq(self.none_val.as_deref(), "active"),
                });
            }
            "each option helper handles Some and None inputs accurately" => {
                let out = self.opt_outputs.as_ref().expect("option ops executed");
                assert!(out.some_is_some);
                assert!(!out.some_is_none);
                assert!(out.none_is_none);
                assert!(!out.none_is_some);

                assert_eq!(out.unwrap_some, "active");
                assert_eq!(out.unwrap_none, "fallback");

                assert!(out.eq_some_match);
                assert!(!out.eq_some_miss);
                assert!(!out.eq_none);
            }
            other => panic!("Unhandled BDD step on line {}: {}", step.line, other),
        }
    }
}

#[test]
fn bdd_core_ops() {
    let path = resolve_workspace_file(
        env!("CARGO_MANIFEST_DIR"),
        "tests/bdd/specs/core_contract_and_ops.feature",
    );
    let feature = parse_feature_file(&path);
    let count = run_feature_with_tag::<OpsWorld>(&feature, "ops", |world, step| {
        world.execute(step);
    });
    assert_eq!(count, 4, "expected 4 @ops scenarios");
}
