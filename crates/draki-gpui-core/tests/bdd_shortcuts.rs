//! Executable BDD runner verifying `@gpui-adapter` scenarios in
//! `tests/bdd/features/15_in_app_shortcuts.feature` against `draki_gpui_core::shortcut`.

use std::path::PathBuf;

use draki_gpui_core::shortcut::keystroke_to_shortcut_event;
use draki_runtime::TargetPlatform;
use draki_runtime::shortcut::Shortcut;

#[derive(Debug, Clone)]
struct Step {
    text: String,
    table: Vec<Vec<String>>,
    line: usize,
}

#[derive(Debug, Clone)]
struct Scenario {
    name: String,
    tags: Vec<String>,
    steps: Vec<Step>,
}

fn parse_feature_scenarios(source: &str) -> Vec<Scenario> {
    let mut scenarios = Vec::new();
    let mut pending_tags: Vec<String> = Vec::new();
    let mut current: Option<Scenario> = None;

    for (idx, raw) in source.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('@') {
            pending_tags.extend(trimmed.split_whitespace().map(str::to_string));
            continue;
        }
        if trimmed.starts_with("Feature:") {
            pending_tags.clear();
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario:") {
            if let Some(prev) = current.take() {
                scenarios.push(prev);
            }
            current = Some(Scenario {
                name: name.trim().to_string(),
                tags: std::mem::take(&mut pending_tags),
                steps: Vec::new(),
            });
            continue;
        }
        if trimmed.starts_with('|') {
            let cells: Vec<String> = trimmed
                .trim_matches('|')
                .split('|')
                .map(|c| c.trim().to_string())
                .collect();
            current
                .as_mut()
                .unwrap_or_else(|| panic!("Table outside scenario at line {line_no}"))
                .steps
                .last_mut()
                .unwrap_or_else(|| panic!("Table without step at line {line_no}"))
                .table
                .push(cells);
            continue;
        }
        if let Some(text) = ["Given ", "When ", "Then ", "And ", "But "]
            .iter()
            .find_map(|p| trimmed.strip_prefix(p))
        {
            current
                .as_mut()
                .unwrap_or_else(|| panic!("Step outside scenario at line {line_no}"))
                .steps
                .push(Step {
                    text: text.trim().to_string(),
                    table: Vec::new(),
                    line: line_no,
                });
        } else if current.is_some() {
            panic!("Unrecognized line {line_no}: {trimmed}");
        }
    }
    if let Some(last) = current.take() {
        scenarios.push(last);
    }
    scenarios
}

fn parse_bool(raw: &str) -> bool {
    match raw {
        "true" => true,
        "false" => false,
        other => panic!("invalid boolean `{other}`"),
    }
}

#[derive(Debug)]
struct AdapterCase {
    keystroke: gpui::Keystroke,
    expected: Option<Shortcut>,
}

#[test]
fn bdd_gpui_shortcut_adapter_feature() {
    let feature_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/bdd/features/15_in_app_shortcuts.feature");
    let source = std::fs::read_to_string(&feature_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", feature_path.display()));
    let scenarios = parse_feature_scenarios(&source);
    let adapter_scenarios: Vec<&Scenario> = scenarios
        .iter()
        .filter(|s| s.tags.iter().any(|t| t == "@gpui-adapter"))
        .collect();
    assert_eq!(
        adapter_scenarios.len(),
        1,
        "expected 1 @gpui-adapter scenario in 15_in_app_shortcuts.feature"
    );

    for scenario in adapter_scenarios {
        let mut cases: Vec<AdapterCase> = Vec::new();
        let mut actual: Vec<Option<Shortcut>> = Vec::new();

        for step in &scenario.steps {
            match step.text.as_str() {
                "GPUI keystroke adapter test cases:" => {
                    assert!(step.table.len() >= 2);
                    cases = step.table[1..]
                        .iter()
                        .map(|row| {
                            let keystroke = gpui::Keystroke {
                                key: row[0].clone(),
                                key_char: (!row[1].is_empty()).then(|| row[1].clone()),
                                modifiers: gpui::Modifiers {
                                    control: parse_bool(&row[2]),
                                    shift: parse_bool(&row[3]),
                                    alt: parse_bool(&row[4]),
                                    platform: parse_bool(&row[5]),
                                    ..gpui::Modifiers::none()
                                },
                            };
                            let expected = if row[6] == "NONE" {
                                None
                            } else {
                                Some(
                                    Shortcut::parse_for_platform(&row[6], TargetPlatform::Linux)
                                        .unwrap_or_else(|e| {
                                            panic!("invalid expected shortcut `{}`: {e}", row[6])
                                        }),
                                )
                            };
                            AdapterCase {
                                keystroke,
                                expected,
                            }
                        })
                        .collect();
                }
                "each GPUI keystroke is converted via keystroke_to_shortcut_event" => {
                    assert!(!cases.is_empty());
                    actual = cases
                        .iter()
                        .map(|c| keystroke_to_shortcut_event(&c.keystroke, false).map(|e| e.shortcut))
                        .collect();
                }
                "every keystroke produces the expected Shortcut or None" => {
                    assert_eq!(actual.len(), cases.len());
                    for (case, got) in cases.iter().zip(actual.iter()) {
                        assert_eq!(
                            *got, case.expected,
                            "mismatch for keystroke {:?} in scenario `{}`",
                            case.keystroke, scenario.name
                        );
                    }
                }
                other => panic!("Unhandled GPUI adapter BDD step on line {}: {other}", step.line),
            }
        }
    }
}
