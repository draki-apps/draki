//! Deterministic `rustc` compile-fail & multi-token span diagnostic integration tests for
//! `draki-contract`. Feeds malformed contracts over `stdin` (`<anon>`) and verifies exact
//! `::core::compile_error!` messages, exact underlined token slices, zero panics/ICEs, and
//! `#![no_implicit_prelude]` + `macro_rules! compile_error` shadowing immunity.

#![deny(warnings, clippy::all, clippy::pedantic)]

use std::cmp::Reverse;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

fn is_proc_macro_dylib_name(file_name: &str) -> bool {
    let valid_ext = Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext, "dylib" | "so" | "dll"));
    if !valid_ext {
        return false;
    }
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let stripped = stem.strip_prefix("lib").unwrap_or(stem);
    stripped == "draki_contract"
        || stripped
            .strip_prefix("draki_contract-")
            .is_some_and(|hash| !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()))
}

fn collect_dylib_candidates(dir: &Path, out: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_proc_macro_dylib_name)
        {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            out.push((mtime, path));
        }
    }
}

fn locate_draki_contract_dylib() -> PathBuf {
    let exe = env::current_exe().expect("test executable path available");
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();

    for ancestor in exe.ancestors().skip(1).take(6) {
        collect_dylib_candidates(ancestor, &mut candidates);
        collect_dylib_candidates(&ancestor.join("deps"), &mut candidates);

        let build_pkg_dir = ancestor.join("build").join("draki-contract");
        if let Ok(hashes) = fs::read_dir(&build_pkg_dir) {
            for hash_entry in hashes.flatten() {
                collect_dylib_candidates(&hash_entry.path().join("out"), &mut candidates);
            }
        }
        if ancestor
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "draki-contract")
            && let Ok(hashes) = fs::read_dir(ancestor)
        {
            for hash_entry in hashes.flatten() {
                collect_dylib_candidates(&hash_entry.path().join("out"), &mut candidates);
            }
        }
        if !candidates.is_empty() {
            break;
        }
    }

    candidates.sort_by_key(|a| Reverse(a.0));
    candidates
        .into_iter()
        .next()
        .map(|(_, p)| p)
        .expect("compiled draki_contract proc-macro library must exist in target directory")
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedRustcError {
    message: String,
    line: usize,
    col: usize,
    underlined: String,
}

fn run_rustc_stdin(dylib: &Path, label: &str, source: &str) -> (String, Vec<ParsedRustcError>) {
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let out_dir = env::temp_dir().join(format!(
        "draki-contract-diag-{}-{label}",
        std::process::id()
    ));
    fs::create_dir_all(&out_dir).expect("create temp out-dir");

    let mut extern_arg = std::ffi::OsString::from("draki_contract=");
    extern_arg.push(dylib.as_os_str());

    let mut child = Command::new(rustc)
        .arg("--crate-name")
        .arg("draki_contract_diag_probe")
        .arg("--crate-type")
        .arg("lib")
        .arg("--edition")
        .arg("2024")
        .arg("--emit=metadata")
        .arg("--color=never")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--extern")
        .arg(extern_arg)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rustc");

    child
        .stdin
        .take()
        .expect("rustc stdin")
        .write_all(source.as_bytes())
        .expect("feed source to rustc");

    let output = child.wait_with_output().expect("wait for rustc");
    let _ = fs::remove_dir_all(&out_dir);

    assert!(
        !output.status.success(),
        "expected malformed contract source to fail compilation"
    );

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        !stderr.contains("panicked") && !stderr.contains("internal compiler error"),
        "proc-macro must never panic or trigger an ICE:\n{stderr}"
    );

    let src_lines: Vec<&str> = source.lines().collect();
    let err_lines: Vec<&str> = stderr.lines().collect();
    let mut parsed = Vec::new();
    let mut idx = 0usize;

    while idx < err_lines.len() {
        if let Some(msg) = err_lines[idx].strip_prefix("error: ") {
            if msg.starts_with("aborting due to") || msg.starts_with("could not compile") {
                idx += 1;
                continue;
            }
            if let Some(loc_line) = err_lines.get(idx + 1)
                && let Some(loc) = loc_line.trim_start().strip_prefix("--> <anon>:")
            {
                let parts: Vec<&str> = loc.split(':').collect();
                if parts.len() == 2
                    && let (Ok(line_no), Ok(col_no)) =
                        (parts[0].parse::<usize>(), parts[1].parse::<usize>())
                {
                    let mut caret_len = 1usize;
                    for look in &err_lines[(idx + 2)..err_lines.len().min(idx + 7)] {
                        if let Some((_, after_pipe)) = look.split_once('|') {
                            let trimmed = after_pipe.trim();
                            if !trimmed.is_empty() && trimmed.chars().all(|c| c == '^') {
                                caret_len = trimmed.len();
                                break;
                            }
                        }
                    }
                    let underlined = src_lines
                        .get(line_no.saturating_sub(1))
                        .and_then(|src_line| {
                            let start = col_no.saturating_sub(1);
                            src_line.get(start..(start + caret_len).min(src_line.len()))
                        })
                        .unwrap_or("")
                        .to_string();
                    parsed.push(ParsedRustcError {
                        message: msg.to_string(),
                        line: line_no,
                        col: col_no,
                        underlined,
                    });
                }
            }
        }
        idx += 1;
    }

    (stderr, parsed)
}

fn find_err<'a>(
    errors: &'a [ParsedRustcError],
    stderr: &str,
    substr: &str,
) -> &'a ParsedRustcError {
    errors
        .iter()
        .find(|e| e.message.contains(substr))
        .unwrap_or_else(|| panic!("missing diagnostic containing `{substr}` in:\n{stderr}"))
}

#[test]
fn model_and_enum_spanned_compile_errors_highlight_exact_tokens() {
    let dylib = locate_draki_contract_dylib();
    let source = r"use draki_contract::{draki_enum, draki_model};

#[draki_model(unexpected = 1)]
pub struct MacroArgModel {
    pub x: i32,
}

#[draki_model]
pub struct TupleModel(pub i32, pub String);

#[draki_model]
pub struct DupModel {
    #[draki(set)]
    /// Interleaved doc must still span the second duplicate `set`!
    #[draki(set)]
    pub query: String,
    #[draki(set, togle)]
    pub other: String,
    #[draki(toggle)]
    pub bad_toggle: Option<bool>,
}

#[draki_enum]
pub enum BadEnum {
    OkUnit,
    BadTuple(String),
    BadStruct { code: i32 },
    #[draki(set)]
    BadHelper,
}
";

    let (stderr, errors) = run_rustc_stdin(&dylib, "model-enum", source);
    assert_eq!(
        find_err(
            &errors,
            &stderr,
            "#[draki_model] does not accept attribute arguments"
        )
        .underlined,
        "unexpected = 1"
    );
    assert_eq!(
        find_err(&errors, &stderr, "not a tuple struct").underlined,
        "(pub i32, pub String)"
    );

    let dup_set = find_err(
        &errors,
        &stderr,
        "duplicate `set` in #[draki(...)] attribute on #[draki_model]",
    );
    assert_eq!(
        dup_set.line, 15,
        "must point to the second #[draki(set)], not line 13"
    );
    assert_eq!(dup_set.underlined, "set");

    assert_eq!(
        find_err(&errors, &stderr, "invalid #[draki(...)] attribute `togle`").underlined,
        "togle"
    );
    assert_eq!(
        find_err(
            &errors,
            &stderr,
            "invalid #[draki(toggle)] field type `Option<bool>`"
        )
        .underlined,
        "Option<bool>"
    );
    assert_eq!(
        find_err(
            &errors,
            &stderr,
            "variant `BadTuple` cannot carry a tuple payload"
        )
        .underlined,
        "(String)"
    );
    assert_eq!(
        find_err(
            &errors,
            &stderr,
            "variant `BadStruct` cannot carry a struct payload"
        )
        .underlined,
        "{ code: i32 }"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("not supported on #[draki_enum] items"))
    );
}

#[test]
fn actions_spanned_compile_errors_highlight_exact_tokens() {
    let dylib = locate_draki_contract_dylib();
    let source = r#"use draki_contract::draki_actions;

pub struct ActionTarget;
pub trait SomeTrait { fn run(&self); }

#[draki_actions]
impl SomeTrait for ActionTarget { fn run(&self) {} }

#[draki_actions]
impl ActionTarget {
    #[draki(then = "match")]
    pub fn kw_then(&mut self) {}
    #[draki(then = "r#self")]
    pub fn forbidden_raw_then(&mut self) {}
    #[draki(then = 404)]
    pub fn non_string_then(&mut self) {}
    #[draki(then = "r#loop")]
    pub fn r#loop(&mut self) {}
    #[draki(on_mount)]
    pub fn wrong_receiver(&self) -> i32 { 0 }
    #[draki(on_mount)]
    pub fn mount_with_arg(&mut self, extra: String) { let _ = extra; }
    #[draki(on_plugin_event = "bad-spec")]
    pub fn missing_colon(&mut self) {}
    #[draki(on_plugin_event = "spark:refresh")]
    pub fn bad_plugin_param_type(&mut self, count: i32) { let _ = count; }
    #[draki(on_plugin_event = "spark:refresh")]
    pub fn too_many_plugin_params(&mut self, a: String, b: String) { let _ = (a, b); }
}
"#;

    let (stderr, errors) = run_rustc_stdin(&dylib, "actions", source);
    let expected = [
        ("not a trait implementation", "for"),
        ("use `r#match` instead", "\"match\""),
        ("`self` cannot be used as a raw identifier", "\"r#self\""),
        ("invalid #[draki(then = 404)]", "404"),
        ("method `loop` cannot reference itself", "\"r#loop\""),
        (
            "method `wrong_receiver` on #[draki_actions] must take `&mut self`",
            "&self",
        ),
        (
            "method `mount_with_arg` on #[draki_actions] cannot accept parameters",
            "extra: String",
        ),
        (
            "expected `\"<plugin>:<kind>\"` containing `:`",
            "\"bad-spec\"",
        ),
        ("invalid parameter type `i32`", "i32"),
        (
            "accepts at most one `String` parameter beyond `&mut self`",
            "b: String",
        ),
    ];
    for (needle, span_text) in expected {
        assert_eq!(find_err(&errors, &stderr, needle).underlined, span_text);
    }
}

#[test]
fn compile_error_uses_fully_qualified_core_path_under_no_implicit_prelude_and_macro_shadowing() {
    let dylib = locate_draki_contract_dylib();

    let hostile_fail_source = r"#![no_implicit_prelude]

macro_rules! compile_error {
    ($($tt:tt)*) => {};
}

#[::draki_contract::draki_model]
pub struct BadInNoPrelude {
    #[draki(toggle)]
    pub count: ::core::primitive::u32,
}
";

    let (stderr, errors) = run_rustc_stdin(&dylib, "no-prelude", hostile_fail_source);
    let diag = find_err(&errors, &stderr, "#[draki(toggle)] requires a `bool` field");
    assert_eq!(diag.underlined, "::core::primitive::u32");
}
