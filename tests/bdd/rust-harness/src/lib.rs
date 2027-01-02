//! Zero-dependency strict Gherkin `.feature` parser and executable BDD runner.
//!
//! Supports feature/scenario `@tags`, feature description lines, `Background:`,
//! `Scenario:`, `Scenario Outline:` + multiple `Examples:` placeholder expansion,
//! data tables (`| a | b |`), and doc strings (`"""`).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKeyword {
    Given,
    When,
    Then,
    And,
    But,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub keyword: StepKeyword,
    pub text: String,
    pub table: Vec<Vec<String>>,
    pub docstring: Option<String>,
    pub line: usize,
}

impl Step {
    /// Converts a Gherkin data table (first row = headers) into row maps.
    pub fn table_maps(&self) -> Vec<BTreeMap<String, String>> {
        assert!(
            self.table.len() >= 2,
            "Step `{}` (line {}) expected a data table with header and at least one row",
            self.text,
            self.line
        );
        let headers = &self.table[0];
        self.table[1..]
            .iter()
            .enumerate()
            .map(|(row_idx, row)| {
                assert_eq!(
                    row.len(),
                    headers.len(),
                    "Step `{}` (line {}) table row {} has {} cells, expected {}",
                    self.text,
                    self.line,
                    row_idx + 1,
                    row.len(),
                    headers.len()
                );
                headers
                    .iter()
                    .zip(row.iter())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .collect()
    }

    /// Returns the single-column values from a 1-column data table (skipping header row).
    pub fn table_column(&self, column: &str) -> Vec<String> {
        self.table_maps()
            .into_iter()
            .map(|mut row| {
                row.remove(column).unwrap_or_else(|| {
                    panic!(
                        "Step `{}` (line {}) missing required table column `{column}`",
                        self.text, self.line
                    )
                })
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub name: String,
    pub tags: Vec<String>,
    pub steps: Vec<Step>,
    pub line: usize,
}

impl Scenario {
    pub fn has_tag(&self, tag: &str) -> bool {
        let normalized = tag.strip_prefix('@').unwrap_or(tag);
        self.tags
            .iter()
            .any(|t| t.strip_prefix('@').unwrap_or(t) == normalized)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    pub name: String,
    pub tags: Vec<String>,
    pub background: Vec<Step>,
    pub scenarios: Vec<Scenario>,
}

struct ExampleBlock {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn parse_tags(trimmed: &str) -> Vec<String> {
    trimmed
        .split_whitespace()
        .filter(|tok| tok.starts_with('@') && tok.len() > 1)
        .map(str::to_string)
        .collect()
}

fn parse_step_line(trimmed: &str, line: usize) -> Option<Step> {
    let prefixes: &[(&str, StepKeyword)] = &[
        ("Given ", StepKeyword::Given),
        ("When ", StepKeyword::When),
        ("Then ", StepKeyword::Then),
        ("And ", StepKeyword::And),
        ("But ", StepKeyword::But),
    ];
    for (prefix, kw) in prefixes {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(Step {
                keyword: kw.clone(),
                text: rest.trim().to_string(),
                table: Vec::new(),
                docstring: None,
                line,
            });
        }
    }
    None
}

fn parse_table_row(trimmed: &str, line: usize) -> Vec<String> {
    assert!(
        trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() >= 2,
        "Malformed Gherkin table row on line {line}: {trimmed}"
    );
    trimmed[1..trimmed.len() - 1]
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// Extracts lowercase outline placeholder identifiers `<snake_case>` without matching
/// PascalCase JSX tags (`<Button>`) or generic types (`<Route>`).
fn find_outline_placeholders(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end_rel) = s[i + 1..].find('>')
        {
            let candidate = &s[i + 1..i + 1 + end_rel];
            let valid = !candidate.is_empty()
                && candidate
                    .bytes()
                    .next()
                    .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
                && candidate
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if valid {
                out.push(candidate);
            }
            i += end_rel + 2;
            continue;
        }
        i += 1;
    }
    out
}

fn assert_all_placeholders_known(
    template_name: &str,
    text: &str,
    line: usize,
    known_headers: &HashSet<&str>,
) {
    for placeholder in find_outline_placeholders(text) {
        assert!(
            known_headers.contains(placeholder),
            "Unknown or unexpanded placeholder `<{placeholder}>` in Scenario Outline `{template_name}` line {line}: {text}"
        );
    }
}

fn expand_outline(template: &Scenario, blocks: &[ExampleBlock]) -> Vec<Scenario> {
    assert!(
        !template.steps.is_empty(),
        "Scenario Outline `{}` has zero steps",
        template.name
    );
    let mut expanded = Vec::new();
    let mut global_idx = 0usize;

    for block in blocks {
        assert!(
            !block.headers.is_empty() && !block.rows.is_empty(),
            "Scenario Outline `{}` has an Examples block without rows",
            template.name
        );
        let known_headers: HashSet<&str> = block.headers.iter().map(String::as_str).collect();
        assert_all_placeholders_known(
            &template.name,
            &template.name,
            template.line,
            &known_headers,
        );
        for step in &template.steps {
            assert_all_placeholders_known(&template.name, &step.text, step.line, &known_headers);
            for trow in &step.table {
                for cell in trow {
                    assert_all_placeholders_known(&template.name, cell, step.line, &known_headers);
                }
            }
            if let Some(doc) = &step.docstring {
                assert_all_placeholders_known(&template.name, doc, step.line, &known_headers);
            }
        }

        for row in &block.rows {
            global_idx += 1;
            assert_eq!(
                row.len(),
                block.headers.len(),
                "Scenario Outline `{}` example {} has {} columns, expected {}",
                template.name,
                global_idx,
                row.len(),
                block.headers.len()
            );
            let mut name = format!("{} [example {}]", template.name, global_idx);
            let mut steps = template.steps.clone();
            for (h, val) in block.headers.iter().zip(row.iter()) {
                let placeholder = format!("<{h}>");
                name = name.replace(&placeholder, val);
                for step in &mut steps {
                    step.text = step.text.replace(&placeholder, val);
                    for trow in &mut step.table {
                        for cell in trow {
                            *cell = cell.replace(&placeholder, val);
                        }
                    }
                    if let Some(doc) = &mut step.docstring {
                        *doc = doc.replace(&placeholder, val);
                    }
                }
            }
            expanded.push(Scenario {
                name,
                tags: template.tags.clone(),
                steps,
                line: template.line,
            });
        }
    }

    assert!(
        !expanded.is_empty(),
        "Scenario Outline `{}` has no Examples rows",
        template.name
    );
    expanded
}

/// Parses a Gherkin `.feature` document into executable [`Feature`] & [`Scenario`] structures.
/// Panics immediately on unrecognized lines inside scenarios, empty scenarios, or malformed outlines/tables.
pub fn parse_feature(source: &str) -> Feature {
    let mut feature_name = String::new();
    let mut feature_tags: Vec<String> = Vec::new();
    let mut seen_feature = false;
    let mut pending_tags: Vec<String> = Vec::new();
    let mut background: Vec<Step> = Vec::new();
    let mut scenarios: Vec<Scenario> = Vec::new();

    enum Section {
        None,
        Background,
        Scenario(Scenario),
        Outline {
            template: Scenario,
            in_examples: bool,
            blocks: Vec<ExampleBlock>,
        },
    }

    let mut current = Section::None;
    let mut in_docstring: Option<(usize, Vec<String>)> = None;

    let attach_docstring = |sec: &mut Section, bg: &mut [Step], doc: String, line_no: usize| {
        let target = match sec {
            Section::Background => bg.last_mut(),
            Section::Scenario(sc) => sc.steps.last_mut(),
            Section::Outline { template, .. } => template.steps.last_mut(),
            Section::None => None,
        };
        let step = target.unwrap_or_else(|| {
            panic!("DocString without preceding step at line {line_no}");
        });
        assert!(
            step.docstring.is_none(),
            "Duplicate DocString on step `{}` at line {line_no}",
            step.text
        );
        step.docstring = Some(doc);
    };

    let flush = |sec: &mut Section, out: &mut Vec<Scenario>| {
        let taken = std::mem::replace(sec, Section::None);
        match taken {
            Section::Scenario(sc) => {
                assert!(
                    !sc.steps.is_empty(),
                    "Scenario `{}` on line {} has zero steps",
                    sc.name,
                    sc.line
                );
                out.push(sc);
            }
            Section::Outline {
                template, blocks, ..
            } => {
                out.extend(expand_outline(&template, &blocks));
            }
            Section::None | Section::Background => {}
        }
    };

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();

        if let Some((indent, ref mut buf)) = in_docstring {
            if trimmed == "\"\"\"" {
                let doc = buf.join("\n");
                in_docstring = None;
                attach_docstring(&mut current, &mut background, doc, line_no);
            } else {
                let stripped = if raw_line.len() >= indent
                    && raw_line.as_bytes()[..indent]
                        .iter()
                        .all(|b| *b == b' ' || *b == b'\t')
                {
                    &raw_line[indent..]
                } else {
                    raw_line.trim_start()
                };
                buf.push(stripped.to_string());
            }
            continue;
        }

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with("\"\"\"") {
            let indent = raw_line.len() - raw_line.trim_start().len();
            in_docstring = Some((indent, Vec::new()));
            continue;
        }
        if trimmed.starts_with('@') {
            pending_tags.extend(parse_tags(trimmed));
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Feature:") {
            assert!(!seen_feature, "Duplicate Feature: header at line {line_no}");
            seen_feature = true;
            feature_name = name.trim().to_string();
            feature_tags = std::mem::take(&mut pending_tags);
            continue;
        }
        if trimmed.starts_with("Background:") {
            flush(&mut current, &mut scenarios);
            pending_tags.clear();
            current = Section::Background;
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario Outline:") {
            flush(&mut current, &mut scenarios);
            let mut tags = feature_tags.clone();
            tags.extend(std::mem::take(&mut pending_tags));
            current = Section::Outline {
                template: Scenario {
                    name: name.trim().to_string(),
                    tags,
                    steps: Vec::new(),
                    line: line_no,
                },
                in_examples: false,
                blocks: Vec::new(),
            };
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario:") {
            flush(&mut current, &mut scenarios);
            let mut tags = feature_tags.clone();
            tags.extend(std::mem::take(&mut pending_tags));
            current = Section::Scenario(Scenario {
                name: name.trim().to_string(),
                tags,
                steps: Vec::new(),
                line: line_no,
            });
            continue;
        }
        if trimmed.starts_with("Examples:") {
            match &mut current {
                Section::Outline {
                    in_examples,
                    blocks,
                    ..
                } => {
                    *in_examples = true;
                    blocks.push(ExampleBlock {
                        headers: Vec::new(),
                        rows: Vec::new(),
                    });
                }
                _ => panic!("`Examples:` outside Scenario Outline on line {line_no}"),
            }
            continue;
        }
        if trimmed.starts_with('|') {
            let row = parse_table_row(trimmed, line_no);
            match &mut current {
                Section::Background => {
                    background
                        .last_mut()
                        .expect("table row without preceding Background step")
                        .table
                        .push(row);
                }
                Section::Scenario(sc) => {
                    sc.steps
                        .last_mut()
                        .expect("table row without preceding Scenario step")
                        .table
                        .push(row);
                }
                Section::Outline {
                    template,
                    in_examples,
                    blocks,
                } => {
                    if *in_examples {
                        let block = blocks
                            .last_mut()
                            .expect("Examples block must exist when in_examples is true");
                        if block.headers.is_empty() {
                            block.headers = row;
                        } else {
                            block.rows.push(row);
                        }
                    } else {
                        template
                            .steps
                            .last_mut()
                            .expect("table row without preceding Outline step")
                            .table
                            .push(row);
                    }
                }
                Section::None => panic!("table row outside scenario on line {line_no}: {trimmed}"),
            }
            continue;
        }
        if let Some(step) = parse_step_line(trimmed, line_no) {
            match &mut current {
                Section::Background => background.push(step),
                Section::Scenario(sc) => sc.steps.push(step),
                Section::Outline { template, .. } => template.steps.push(step),
                Section::None => panic!("step outside scenario on line {line_no}: {trimmed}"),
            }
        } else if matches!(current, Section::None) && seen_feature && scenarios.is_empty() {
            // Feature narrative lines (e.g. "As a ...", "I want ...", "So that ...").
        } else {
            panic!("Unrecognized Gherkin line {line_no}: {trimmed}");
        }
    }

    assert!(in_docstring.is_none(), "Unterminated DocString in feature");
    flush(&mut current, &mut scenarios);
    assert!(
        !feature_name.is_empty(),
        "Gherkin feature file missing `Feature:` header"
    );
    assert!(
        !scenarios.is_empty(),
        "Gherkin feature `{feature_name}` contains zero scenarios"
    );

    Feature {
        name: feature_name,
        tags: feature_tags,
        background,
        scenarios,
    }
}

/// Loads and parses a `.feature` file from disk.
pub fn parse_feature_file(path: impl AsRef<Path>) -> Feature {
    let path = path.as_ref();
    let source = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("failed to read Gherkin feature `{}`: {err}", path.display()));
    parse_feature(&source)
}

/// Resolves a workspace-relative path (e.g. `"tests/bdd/specs/plugin_window.feature"`)
/// starting from `crate_manifest_dir` (`env!("CARGO_MANIFEST_DIR")`).
pub fn resolve_workspace_file(crate_manifest_dir: &str, relative: &str) -> PathBuf {
    let mut dir = PathBuf::from(crate_manifest_dir);
    loop {
        let candidate = dir.join(relative);
        if candidate.exists() {
            return candidate;
        }
        if !dir.pop() {
            panic!("could not resolve workspace file `{relative}` from `{crate_manifest_dir}`");
        }
    }
}

/// Runs every scenario in `feature` against `exec_step`, creating a fresh world per scenario.
pub fn run_feature<W: Default>(
    feature: &Feature,
    mut exec_step: impl FnMut(&mut W, &Step),
) -> usize {
    for scenario in &feature.scenarios {
        let mut world = W::default();
        for step in feature.background.iter().chain(scenario.steps.iter()) {
            exec_step(&mut world, step);
        }
    }
    feature.scenarios.len()
}

/// Runs all scenarios in `feature` matching `tag`, asserting at least one scenario matched.
pub fn run_feature_with_tag<W: Default>(
    feature: &Feature,
    tag: &str,
    mut exec_step: impl FnMut(&mut W, &Step),
) -> usize {
    let mut executed = 0;
    for scenario in &feature.scenarios {
        if !scenario.has_tag(tag) {
            continue;
        }
        let mut world = W::default();
        for step in feature.background.iter().chain(scenario.steps.iter()) {
            exec_step(&mut world, step);
        }
        executed += 1;
    }
    assert!(
        executed > 0,
        "No scenarios matched tag `{tag}` in feature `{}`",
        feature.name
    );
    executed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_feature_narrative_tags_background_outlines_tables_and_docstrings() {
        let src = r#"
@headless @plugin
Feature: Harness Self Test
  As a contributor
  I want strict Gherkin parsing
  So that every scenario executes reliably

  Background:
    Given a clean test world

  @rust
  Scenario: Table and docstring support
    Given config rows:
      | key   | value |
      | alpha | 1     |
    When payload is applied:
      """json
      {"ok": true}
      """
    Then key "alpha" equals "1"

  @rust @outline
  Scenario Outline: Multiply <input>
    When input is "<input>"
    Then doubled is "<output>"

    Examples: Small numbers
      | input | output |
      | 2     | 4      |

    Examples: Larger numbers
      | input | output |
      | 5     | 10     |
"#;
        let feature = parse_feature(src);
        assert_eq!(feature.name, "Harness Self Test");
        assert_eq!(feature.tags, vec!["@headless", "@plugin"]);
        assert_eq!(feature.background.len(), 1);
        assert_eq!(feature.scenarios.len(), 3);
        assert!(feature.scenarios[0].has_tag("rust"));
        assert!(feature.scenarios[0].has_tag("@headless"));
        assert_eq!(
            feature.scenarios[0].steps[0].table_maps()[0]["key"],
            "alpha"
        );
        assert_eq!(
            feature.scenarios[0].steps[1].docstring.as_deref(),
            Some("{\"ok\": true}")
        );
        assert_eq!(feature.scenarios[1].steps[0].text, "input is \"2\"");
        assert_eq!(feature.scenarios[2].steps[1].text, "doubled is \"10\"");

        let mut total_steps = 0usize;
        let count = run_feature_with_tag::<usize>(&feature, "outline", |w, _s| {
            *w += 1;
            total_steps += 1;
        });
        assert_eq!(count, 2);
        assert_eq!(
            total_steps, 6,
            "2 scenarios * (1 background + 2 outline steps)"
        );
    }

    #[test]
    #[should_panic(expected = "Unknown or unexpanded placeholder `<inpt>`")]
    fn rejects_misspelled_outline_placeholder() {
        let src = r#"
Feature: Typo Outline
  Scenario Outline: Broken
    When input is "<inpt>"

    Examples:
      | input |
      | 1     |
"#;
        let _ = parse_feature(src);
    }
}
