//! Executable BDD runner verifying `@runtime` scenarios in
//! `tests/bdd/features/15_in_app_shortcuts.feature` directly against `draki_runtime::shortcut`.

use std::path::PathBuf;

use draki_runtime::TargetPlatform;
use draki_runtime::shortcut::{
    KeyCode, Shortcut, ShortcutBinding, ShortcutKeyEvent, ShortcutModifiers, ShortcutParseError,
};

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
    let mut seen_feature = false;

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
            seen_feature = true;
            pending_tags.clear();
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("Scenario:") {
            if let Some(prev) = current.take() {
                assert!(
                    !prev.steps.is_empty(),
                    "Scenario `{}` has no steps",
                    prev.name
                );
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
            let sc = current
                .as_mut()
                .unwrap_or_else(|| panic!("Table row outside Scenario at line {line_no}"));
            let last_step = sc
                .steps
                .last_mut()
                .unwrap_or_else(|| panic!("Table row without preceding step at line {line_no}"));
            last_step.table.push(cells);
            continue;
        }
        let step_text = ["Given ", "When ", "Then ", "And ", "But "]
            .iter()
            .find_map(|prefix| trimmed.strip_prefix(prefix));
        if let Some(text) = step_text {
            let sc = current
                .as_mut()
                .unwrap_or_else(|| panic!("Step outside Scenario at line {line_no}"));
            sc.steps.push(Step {
                text: text.trim().to_string(),
                table: Vec::new(),
                line: line_no,
            });
        } else if current.is_some() {
            panic!("Unrecognized Gherkin line {line_no}: {trimmed}");
        } else {
            assert!(
                seen_feature,
                "Unexpected line before Feature at line {line_no}: {trimmed}"
            );
        }
    }

    if let Some(last) = current.take() {
        assert!(
            !last.steps.is_empty(),
            "Scenario `{}` has no steps",
            last.name
        );
        scenarios.push(last);
    }
    scenarios
}

fn parse_platform(raw: &str) -> TargetPlatform {
    match raw {
        "macos" => TargetPlatform::Macos,
        "linux" => TargetPlatform::Linux,
        "windows" => TargetPlatform::Windows,
        other => panic!("unknown platform `{other}`"),
    }
}

fn parse_bool(raw: &str) -> bool {
    match raw {
        "true" => true,
        "false" => false,
        other => panic!("invalid boolean `{other}`"),
    }
}

/// Builds a [`ShortcutBinding`] independently of [`Shortcut::parse_for_platform`] so tests can
/// non-circularly cross-check `ShortcutBinding::resolve_for_platform` against the real parser.
fn binding_from_spec(spec: &str, allow_in_input: bool, repeat: bool) -> ShortcutBinding {
    let mut modifiers = ShortcutModifiers::NONE;
    let mut cmd_or_ctrl = false;
    let mut key = None;
    for tok in spec.split('+').map(str::trim) {
        match tok.to_ascii_uppercase().as_str() {
            "CMDORCTRL" | "COMMANDORCONTROL" | "CMDORCONTROL" | "COMMANDORCTRL" | "MOD" => {
                cmd_or_ctrl = true;
            }
            "CTRL" | "CONTROL" => modifiers.insert(ShortcutModifiers::CONTROL),
            "SHIFT" => modifiers.insert(ShortcutModifiers::SHIFT),
            "ALT" | "OPTION" => modifiers.insert(ShortcutModifiers::ALT),
            "META" | "CMD" | "COMMAND" | "SUPER" => modifiers.insert(ShortcutModifiers::META),
            other => {
                key = Some(
                    KeyCode::parse_token(other)
                        .unwrap_or_else(|| panic!("unknown test key token `{other}`")),
                );
            }
        }
    }
    ShortcutBinding::new(
        modifiers,
        cmd_or_ctrl,
        key.expect("binding must specify main key"),
        allow_in_input,
        repeat,
    )
}

fn expected_invalid_reason(input: &str) -> &'static str {
    match input {
        "Ctrl+Shift" => "non-modifier main key",
        "Ctrl+Control+A" | "CmdOrCtrl+Cmd+K" | "CmdOrCtrl+Ctrl+K" => "duplicate modifier",
        "Ctrl+A+B" => "multiple main keys",
        "Ctrl+A+Shift" => "must appear before the main key",
        "Ctrl++A" => "empty token",
        "Ctrl+UnknownKey" => "unrecognized modifier or key",
        other => panic!("add expected parse error diagnostic for `{other}`"),
    }
}

#[derive(Default)]
struct RuntimeWorld {
    raw_shortcut: Option<String>,
    resolved_rows: Vec<(TargetPlatform, String)>,
    invalid_inputs: Vec<String>,
    parse_results: Vec<(String, Result<Shortcut, ShortcutParseError>)>,
    bindings: Vec<(ShortcutBinding, bool, String)>,
    last_triggered: Option<String>,
}

impl RuntimeWorld {
    fn execute_step(&mut self, step: &Step) {
        let text = step.text.as_str();

        if let Some(rest) = text.strip_prefix("a declarative shortcut \"")
            && let Some(raw) = rest.strip_suffix('"')
        {
            self.raw_shortcut = Some(raw.to_string());
            return;
        }

        if text == "resolved for target platforms:" {
            assert!(step.table.len() >= 2, "expected header + platform rows");
            self.resolved_rows = step.table[1..]
                .iter()
                .map(|row| (parse_platform(&row[0]), row[1].clone()))
                .collect();
            return;
        }

        if text == "the TypeScript IR keeps cmd_or_ctrl unresolved for target-portable codegen" {
            // Verified in TypeScript BDD runner; Rust verifies ShortcutBinding portability across
            // target platforms (distinct macOS vs Linux resolution, identical Linux vs Windows).
            let raw = self
                .raw_shortcut
                .as_deref()
                .expect("declarative shortcut set");
            let binding = binding_from_spec(raw, false, false);
            let mac = binding.resolve_for_platform(TargetPlatform::Macos);
            let linux = binding.resolve_for_platform(TargetPlatform::Linux);
            let windows = binding.resolve_for_platform(TargetPlatform::Windows);
            assert_ne!(
                mac, linux,
                "CmdOrCtrl binding must resolve differently on macOS vs Linux"
            );
            assert_eq!(
                linux, windows,
                "CmdOrCtrl binding must resolve identically on Linux and Windows"
            );
            return;
        }

        if text
            == "Rust ShortcutBinding resolves each target platform identically to Shortcut::parse_for_platform"
        {
            let raw = self
                .raw_shortcut
                .as_deref()
                .expect("declarative shortcut set");
            let binding = binding_from_spec(raw, false, false);
            assert!(!self.resolved_rows.is_empty());
            for (platform, expected_display) in &self.resolved_rows {
                let via_binding = binding.resolve_for_platform(*platform);
                let via_parser = Shortcut::parse_for_platform(raw, *platform)
                    .expect("valid shortcut must parse");
                assert_eq!(via_binding, via_parser);
                assert_eq!(via_binding.to_string(), *expected_display);
            }
            return;
        }

        if text == "invalid shortcut strings:" {
            assert!(step.table.len() >= 2, "expected header + invalid rows");
            self.invalid_inputs = step.table[1..].iter().map(|row| row[0].clone()).collect();
            return;
        }

        if text == "each shortcut string is parsed" {
            self.parse_results = self
                .invalid_inputs
                .iter()
                .map(|input| {
                    (
                        input.clone(),
                        Shortcut::parse_for_platform(input, TargetPlatform::Linux),
                    )
                })
                .collect();
            return;
        }

        if text
            == "every invalid shortcut fails with a structured parse error in both TypeScript and Rust"
        {
            assert!(!self.parse_results.is_empty());
            for (input, res) in &self.parse_results {
                let err = res
                    .as_ref()
                    .expect_err(&format!("input `{input}` must fail on Linux"));
                for (platform, candidate_err) in [
                    (TargetPlatform::Linux, err.clone()),
                    (
                        TargetPlatform::Macos,
                        Shortcut::parse_for_platform(input, TargetPlatform::Macos)
                            .expect_err(&format!("input `{input}` must also fail on macOS")),
                    ),
                    (
                        TargetPlatform::Windows,
                        Shortcut::parse_for_platform(input, TargetPlatform::Windows)
                            .expect_err(&format!("input `{input}` must also fail on Windows")),
                    ),
                ] {
                    if input.trim().is_empty() {
                        assert_eq!(
                            candidate_err,
                            ShortcutParseError::EmptyShortcut,
                            "expected EmptyShortcut on {platform:?}"
                        );
                    } else {
                        let expected_reason = expected_invalid_reason(input);
                        match candidate_err {
                            ShortcutParseError::InvalidShortcut {
                                input: err_input,
                                reason,
                            } => {
                                assert_eq!(err_input, *input);
                                assert!(
                                    reason.contains(expected_reason),
                                    "expected `{expected_reason}` for `{input}` on {platform:?}, got `{reason}`"
                                );
                            }
                            other => panic!(
                                "expected InvalidShortcut({expected_reason}) for `{input}` on {platform:?}, got {other:?}"
                            ),
                        }
                    }
                }
            }
            return;
        }

        if text == "a runtime shortcut scope with bindings:" {
            assert!(step.table.len() >= 2, "expected header + binding rows");
            self.bindings = step.table[1..]
                .iter()
                .map(|row| {
                    (
                        binding_from_spec(&row[1], parse_bool(&row[2]), parse_bool(&row[3])),
                        parse_bool(&row[4]),
                        row[0].clone(),
                    )
                })
                .collect();
            return;
        }

        if let Some(rest) = text.strip_prefix("I press \"") {
            let parts: Vec<&str> = rest.split('"').collect();
            assert_eq!(
                parts.len(),
                10,
                "unexpected press step syntax on line {}: {text}",
                step.line
            );
            let shortcut_str = parts[0];
            let platform = parse_platform(parts[2]);
            let input_focused = parse_bool(parts[4]);
            let captured = parse_bool(parts[6]);
            let repeat = parse_bool(parts[8]);

            let shortcut = Shortcut::parse_for_platform(shortcut_str, platform)
                .unwrap_or_else(|e| panic!("invalid event shortcut `{shortcut_str}`: {e}"));
            let event = ShortcutKeyEvent::new(shortcut, repeat, captured);

            // Evaluate registered bindings in LIFO order; emitted LIFO codegen is authoritatively
            // verified by `packages/core/test/shortcut.bdd.test.tsx` (`@codegen`).
            self.last_triggered = self
                .bindings
                .iter()
                .rev()
                .find(|(binding, when_active, _)| {
                    *when_active
                        && binding.matches_event_for_platform(event, input_focused, platform)
                })
                .map(|(_, _, name)| name.clone());
            return;
        }

        if let Some(rest) = text.strip_prefix("binding \"") {
            let parts: Vec<&str> = rest.split('"').collect();
            assert_eq!(
                parts.len(),
                4,
                "unexpected condition toggle on line {}: {text}",
                step.line
            );
            let name = parts[0];
            let next_val = parse_bool(parts[2]);
            let entry = self
                .bindings
                .iter_mut()
                .find(|(_, _, binding_name)| binding_name == name)
                .unwrap_or_else(|| panic!("unknown binding `{name}`"));
            entry.1 = next_val;
            return;
        }

        if text == "no shortcut triggers" {
            assert_eq!(
                self.last_triggered, None,
                "expected no shortcut to trigger on line {}, but `{:?}` fired",
                step.line, self.last_triggered
            );
            return;
        }

        if let Some(rest) = text.strip_prefix("shortcut \"")
            && let Some(expected) = rest.strip_suffix("\" triggers")
        {
            assert_eq!(
                self.last_triggered.as_deref(),
                Some(expected),
                "expected shortcut `{expected}` on line {}, got `{:?}`",
                step.line,
                self.last_triggered
            );
            return;
        }

        panic!("Unhandled BDD step on line {}: {}", step.line, step.text);
    }
}

#[test]
fn bdd_in_app_shortcuts_runtime_feature() {
    let feature_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/bdd/features/15_in_app_shortcuts.feature");
    let source = std::fs::read_to_string(&feature_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", feature_path.display()));
    let scenarios = parse_feature_scenarios(&source);
    let runtime_scenarios: Vec<&Scenario> = scenarios
        .iter()
        .filter(|s| s.tags.iter().any(|t| t == "@runtime"))
        .collect();
    assert_eq!(
        runtime_scenarios.len(),
        5,
        "expected 5 @runtime scenarios in 15_in_app_shortcuts.feature"
    );

    for scenario in runtime_scenarios {
        let mut world = RuntimeWorld::default();
        for step in &scenario.steps {
            world.execute_step(step);
        }
    }
}

#[test]
fn parses_all_cmd_or_ctrl_aliases_via_real_parser_across_platforms() {
    let aliases = [
        "CmdOrCtrl+Shift+K",
        "CommandOrControl+Shift+K",
        "CmdOrControl+Shift+K",
        "CommandOrCtrl+Shift+K",
        "Mod+Shift+K",
        "commandorcontrol+shift+k",
    ];
    let binding = ShortcutBinding::new(ShortcutModifiers::SHIFT, true, KeyCode::KeyK, false, false);
    let expected_mac = Shortcut::new(
        ShortcutModifiers::META.union(ShortcutModifiers::SHIFT),
        KeyCode::KeyK,
    );
    let expected_ctrl = Shortcut::new(
        ShortcutModifiers::CONTROL.union(ShortcutModifiers::SHIFT),
        KeyCode::KeyK,
    );
    assert_eq!(
        binding.resolve_for_platform(TargetPlatform::Macos),
        expected_mac
    );
    assert_eq!(
        binding.resolve_for_platform(TargetPlatform::Linux),
        expected_ctrl
    );
    assert_eq!(
        binding.resolve_for_platform(TargetPlatform::Windows),
        expected_ctrl
    );
    assert_eq!(
        binding.resolve_for_platform(TargetPlatform::Wasm),
        expected_ctrl
    );

    for alias in aliases {
        for (platform, expected) in [
            (TargetPlatform::Macos, expected_mac),
            (TargetPlatform::Linux, expected_ctrl),
            (TargetPlatform::Windows, expected_ctrl),
            (TargetPlatform::Wasm, expected_ctrl),
        ] {
            let parsed = Shortcut::parse_for_platform(alias, platform)
                .unwrap_or_else(|e| panic!("failed to parse `{alias}` on {platform:?}: {e}"));
            assert_eq!(parsed, expected, "{platform:?} mismatch for `{alias}`");
            assert_eq!(
                parsed,
                binding.resolve_for_platform(platform),
                "binding/parser mismatch for `{alias}` on {platform:?}"
            );
        }
    }

    for conflicting in [
        "CommandOrControl+Cmd+K",
        "CommandOrControl+Ctrl+K",
        "CmdOrControl+Meta+K",
        "CommandOrCtrl+Control+K",
    ] {
        for platform in [
            TargetPlatform::Macos,
            TargetPlatform::Linux,
            TargetPlatform::Windows,
        ] {
            match Shortcut::parse_for_platform(conflicting, platform) {
                Err(ShortcutParseError::InvalidShortcut { input, reason }) => {
                    assert_eq!(input, conflicting);
                    assert!(
                        reason.contains("duplicate modifier"),
                        "expected duplicate modifier error for `{conflicting}` on {platform:?}, got `{reason}`"
                    );
                }
                other => panic!(
                    "expected InvalidShortcut(duplicate modifier) for `{conflicting}` on {platform:?}, got {other:?}"
                ),
            }
        }
    }
}
