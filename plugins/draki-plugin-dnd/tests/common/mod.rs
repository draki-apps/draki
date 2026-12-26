//! Zero-dependency strict Gherkin `.feature` parser and step runner for executable BDD tests.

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
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub name: String,
    pub steps: Vec<Step>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feature {
    pub name: String,
    pub background: Vec<Step>,
    pub scenarios: Vec<Scenario>,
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

fn expand_outline(template: &Scenario, headers: &[String], rows: &[Vec<String>]) -> Vec<Scenario> {
    assert!(
        !template.steps.is_empty(),
        "Scenario Outline `{}` has zero steps",
        template.name
    );
    rows.iter()
        .enumerate()
        .map(|(idx, row)| {
            assert_eq!(
                row.len(),
                headers.len(),
                "Scenario Outline `{}` example {} has {} columns, expected {}",
                template.name,
                idx + 1,
                row.len(),
                headers.len()
            );
            let mut name = format!("{} [example {}]", template.name, idx + 1);
            let mut steps = template.steps.clone();
            for (h, val) in headers.iter().zip(row.iter()) {
                let placeholder = format!("<{h}>");
                name = name.replace(&placeholder, val);
                for step in &mut steps {
                    step.text = step.text.replace(&placeholder, val);
                    for trow in &mut step.table {
                        for cell in trow {
                            *cell = cell.replace(&placeholder, val);
                        }
                    }
                }
            }
            for step in &steps {
                assert!(
                    !step.text.contains('<') && !step.text.contains('>'),
                    "Unexpanded placeholder in Scenario Outline `{}` line {}: {}",
                    template.name,
                    step.line,
                    step.text
                );
            }
            Scenario {
                name,
                steps,
                line: template.line,
            }
        })
        .collect()
}

/// Parses a Gherkin `.feature` document into executable [`Feature`] & [`Scenario`] structures.
/// Panics immediately on unrecognized lines, empty scenarios, or malformed outlines/tables.
pub fn parse_feature(source: &str) -> Feature {
    let mut feature_name = String::new();
    let mut background: Vec<Step> = Vec::new();
    let mut scenarios: Vec<Scenario> = Vec::new();

    enum Section {
        None,
        Background,
        Scenario(Scenario),
        Outline {
            template: Scenario,
            in_examples: bool,
            headers: Vec<String>,
            rows: Vec<Vec<String>>,
        },
    }

    let mut current = Section::None;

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
                template,
                headers,
                rows,
                ..
            } => {
                assert!(
                    !rows.is_empty(),
                    "Scenario Outline `{}` has no Examples rows",
                    template.name
                );
                out.extend(expand_outline(&template, &headers, &rows));
            }
            Section::None | Section::Background => {}
        }
    };

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('@') {
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Feature:") {
            feature_name = name.trim().to_string();
            continue;
        }
        if trimmed.starts_with("Background:") {
            flush(&mut current, &mut scenarios);
            current = Section::Background;
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario Outline:") {
            flush(&mut current, &mut scenarios);
            current = Section::Outline {
                template: Scenario {
                    name: name.trim().to_string(),
                    steps: Vec::new(),
                    line: line_no,
                },
                in_examples: false,
                headers: Vec::new(),
                rows: Vec::new(),
            };
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario:") {
            flush(&mut current, &mut scenarios);
            current = Section::Scenario(Scenario {
                name: name.trim().to_string(),
                steps: Vec::new(),
                line: line_no,
            });
            continue;
        }
        if trimmed.starts_with("Examples:") {
            match &mut current {
                Section::Outline { in_examples, .. } => *in_examples = true,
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
                    headers,
                    rows,
                } => {
                    if *in_examples {
                        if headers.is_empty() {
                            *headers = row;
                        } else {
                            rows.push(row);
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
        } else if !matches!(current, Section::None) {
            panic!("Unrecognized Gherkin line {line_no} inside section: {trimmed}");
        } else {
            panic!("Unrecognized Gherkin top-level line {line_no}: {trimmed}");
        }
    }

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
        background,
        scenarios,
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
