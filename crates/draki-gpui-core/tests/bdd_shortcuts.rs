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
        let mut actual_non_repeat: Vec<Option<draki_runtime::shortcut::ShortcutKeyEvent>> =
            Vec::new();
        let mut actual_repeat: Vec<Option<draki_runtime::shortcut::ShortcutKeyEvent>> = Vec::new();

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
                    actual_non_repeat = cases
                        .iter()
                        .map(|c| keystroke_to_shortcut_event(&c.keystroke, false))
                        .collect();
                    actual_repeat = cases
                        .iter()
                        .map(|c| keystroke_to_shortcut_event(&c.keystroke, true))
                        .collect();
                }
                "every keystroke produces the expected Shortcut or None" => {
                    assert_eq!(actual_non_repeat.len(), cases.len());
                    assert_eq!(actual_repeat.len(), cases.len());
                    for ((case, got_once), got_rep) in cases
                        .iter()
                        .zip(actual_non_repeat.iter())
                        .zip(actual_repeat.iter())
                    {
                        assert_eq!(
                            got_once.map(|e| e.shortcut),
                            case.expected,
                            "mismatch for keystroke {:?} in scenario `{}`",
                            case.keystroke,
                            scenario.name
                        );
                        assert_eq!(
                            got_rep.map(|e| e.shortcut),
                            case.expected,
                            "repeat mismatch for keystroke {:?} in scenario `{}`",
                            case.keystroke,
                            scenario.name
                        );
                        if let Some(ev) = got_once {
                            assert!(!ev.repeat, "expected repeat=false for {:?}", case.keystroke);
                            assert!(!ev.captured);
                        }
                        if let Some(ev) = got_rep {
                            assert!(ev.repeat, "expected repeat=true for {:?}", case.keystroke);
                            assert!(!ev.captured);
                        }
                    }
                }
                other => panic!(
                    "Unhandled GPUI adapter BDD step on line {}: {other}",
                    step.line
                ),
            }
        }
    }
}

#[test]
fn gpui_adapter_rejects_dead_keys_and_ime_and_propagates_repeat() {
    use draki_runtime::shortcut::{KeyCode, ShortcutKeyEvent, ShortcutModifiers};

    let ctrl_k = gpui::Keystroke {
        key: "k".to_string(),
        key_char: None,
        modifiers: gpui::Modifiers::control(),
    };
    assert_eq!(
        keystroke_to_shortcut_event(&ctrl_k, false),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::KeyK),
            false,
            false,
        ))
    );
    assert_eq!(
        keystroke_to_shortcut_event(&ctrl_k, true),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::CONTROL, KeyCode::KeyK),
            true,
            false,
        ))
    );

    // Real GPUI 0.3 shifted punctuation (`modifiers.shift == false` on macOS/Linux/Windows).
    let shift_slash = gpui::Keystroke {
        key: "?".to_string(),
        key_char: Some("?".to_string()),
        modifiers: gpui::Modifiers::none(),
    };
    assert_eq!(
        keystroke_to_shortcut_event(&shift_slash, false),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Slash),
            false,
            false,
        ))
    );
    let cmd_shift_slash = gpui::Keystroke {
        key: "?".to_string(),
        key_char: None,
        modifiers: gpui::Modifiers::command(),
    };
    assert_eq!(
        keystroke_to_shortcut_event(&cmd_shift_slash, false),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(
                ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
                KeyCode::Slash
            ),
            false,
            false,
        ))
    );

    // Dead keys (macOS/Windows `"dead"` and Linux XKB `"dead_*"`) are always ignored.
    for key in [
        "dead",
        "Dead",
        "DEAD",
        "dead_grave",
        "dead_acute",
        "dead_tilde",
    ] {
        for (key_char, modifiers) in [
            (Some("/"), gpui::Modifiers::control()),
            (Some("!"), gpui::Modifiers::shift()),
            (None, gpui::Modifiers::none()),
        ] {
            let ks = gpui::Keystroke {
                key: key.to_string(),
                key_char: key_char.map(str::to_string),
                modifiers,
            };
            assert!(
                keystroke_to_shortcut_event(&ks, false).is_none(),
                "dead key {ks:?} must be ignored"
            );
            assert!(
                keystroke_to_shortcut_event(&ks, true).is_none(),
                "repeated dead key {ks:?} must be ignored"
            );
        }
    }

    // Active IME composition in GPUI 0.3: bare printable keys with `key_char: None`.
    for key in ["a", "?", "/", "space"] {
        let ime_ks = gpui::Keystroke {
            key: key.to_string(),
            key_char: None,
            modifiers: gpui::Modifiers::none(),
        };
        assert!(
            ime_ks.is_ime_in_progress(),
            "test fixture {ime_ks:?} must satisfy is_ime_in_progress()"
        );
        assert!(
            keystroke_to_shortcut_event(&ime_ks, false).is_none(),
            "IME-in-progress keystroke {ime_ks:?} must be ignored"
        );
        assert!(
            keystroke_to_shortcut_event(&ime_ks, true).is_none(),
            "repeated IME-in-progress keystroke {ime_ks:?} must be ignored"
        );
    }

    // Bare/shifted Enter and Tab map cleanly even when desktop backends emit `key_char: None`.
    for (key, key_char, modifiers, expected) in [
        (
            "enter",
            None,
            gpui::Modifiers::none(),
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Enter),
        ),
        (
            "enter",
            Some("\n"),
            gpui::Modifiers::none(),
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Enter),
        ),
        (
            "enter",
            None,
            gpui::Modifiers::shift(),
            Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Enter),
        ),
        (
            "tab",
            None,
            gpui::Modifiers::none(),
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Tab),
        ),
        (
            "tab",
            Some("\t"),
            gpui::Modifiers::none(),
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::Tab),
        ),
        (
            "tab",
            None,
            gpui::Modifiers::shift(),
            Shortcut::new(ShortcutModifiers::SHIFT, KeyCode::Tab),
        ),
    ] {
        let ks = gpui::Keystroke {
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
            modifiers,
        };
        assert_eq!(
            keystroke_to_shortcut_event(&ks, false),
            Some(ShortcutKeyEvent::new(expected, false, false)),
            "expected {expected} for {ks:?}"
        );
    }

    // Modified keys with populated `key_char` prioritize `key` over `key_char`.
    let option_p = gpui::Keystroke {
        key: "p".to_string(),
        key_char: Some("π".to_string()),
        modifiers: gpui::Modifiers::alt(),
    };
    assert_eq!(
        keystroke_to_shortcut_event(&option_p, false),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::ALT, KeyCode::KeyP),
            false,
            false,
        ))
    );

    // Completed non-IME printable keys carry `key_char: Some(...)` and still map cleanly.
    let bare_a = gpui::Keystroke {
        key: "a".to_string(),
        key_char: Some("a".to_string()),
        modifiers: gpui::Modifiers::none(),
    };
    assert!(!bare_a.is_ime_in_progress());
    assert_eq!(
        keystroke_to_shortcut_event(&bare_a, true),
        Some(ShortcutKeyEvent::new(
            Shortcut::new(ShortcutModifiers::NONE, KeyCode::KeyA),
            true,
            false,
        ))
    );

    // Released standalone modifiers (`Modifiers::none()`) also return None.
    for key in ["shift", "control", "alt", "platform", "function"] {
        let ks = gpui::Keystroke {
            key: key.to_string(),
            key_char: None,
            modifiers: gpui::Modifiers::none(),
        };
        assert!(
            keystroke_to_shortcut_event(&ks, false).is_none(),
            "standalone modifier `{key}` must return None"
        );
    }
}
