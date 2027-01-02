pub mod bundle;
pub mod cli;
pub mod config;
pub mod dev;
pub mod doctor;
pub mod inspect;
pub mod manifest;
pub mod pm;
pub mod runner;
pub mod scaffold;

use std::ffi::OsString;

use anyhow::Result;
use clap::Parser;

use crate::cli::{Cli, dispatch};

/// Entrypoint shared by both `draki` and `cargo-draki` binaries.
pub fn run() -> Result<()> {
    let normalized = normalize_argv(std::env::args_os());
    let cli = Cli::parse_from(normalized);
    dispatch(cli)
}

/// Normalizes process argv so both `draki <cmd>` and `cargo draki <cmd>`
/// (where Cargo passes `["cargo-draki", "draki", <cmd>, ...]`) parse identically.
pub fn normalize_argv<I>(args: I) -> Vec<OsString>
where
    I: IntoIterator<Item = OsString>,
{
    let mut vec: Vec<OsString> = args.into_iter().collect();
    let invoked_as_cargo_subcommand = vec
        .first()
        .and_then(|arg| arg.to_str())
        .is_some_and(is_cargo_draki_binary);

    if invoked_as_cargo_subcommand && vec.get(1).is_some_and(|arg| arg == "draki") {
        vec.remove(1);
    }
    vec
}

fn is_cargo_draki_binary(argv0: &str) -> bool {
    let file_name = argv0.rsplit(['/', '\\']).next().unwrap_or(argv0);
    file_name.eq_ignore_ascii_case("cargo-draki")
        || file_name.eq_ignore_ascii_case("cargo-draki.exe")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Commands;

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn normalizes_cargo_draki_subcommand_argv() {
        assert_eq!(
            normalize_argv(os_args(&["cargo-draki", "draki", "build", "--release"])),
            os_args(&["cargo-draki", "build", "--release"])
        );
        assert_eq!(
            normalize_argv(os_args(&["/usr/local/bin/cargo-draki", "draki", "sync"])),
            os_args(&["/usr/local/bin/cargo-draki", "sync"])
        );
        assert_eq!(
            normalize_argv(os_args(&[
                r"C:\Users\dev\.cargo\bin\cargo-draki.exe",
                "draki",
                "init",
                "my-app"
            ])),
            os_args(&[r"C:\Users\dev\.cargo\bin\cargo-draki.exe", "init", "my-app"])
        );
    }

    #[test]
    fn preserves_direct_draki_and_non_subcommand_argv() {
        assert_eq!(
            normalize_argv(os_args(&["draki", "build", "--codegen-only"])),
            os_args(&["draki", "build", "--codegen-only"])
        );
        assert_eq!(
            normalize_argv(os_args(&["cargo-draki", "build"])),
            os_args(&["cargo-draki", "build"])
        );
        assert_eq!(
            normalize_argv(os_args(&["draki", "draki", "build"])),
            os_args(&["draki", "draki", "build"])
        );
    }

    #[test]
    fn clap_parses_both_draki_and_cargo_draki_identically() {
        let direct = Cli::try_parse_from(normalize_argv(os_args(&[
            "draki",
            "build",
            "--codegen-only",
            "--release",
        ])))
        .expect("direct draki build parses");

        let via_cargo = Cli::try_parse_from(normalize_argv(os_args(&[
            "cargo-draki",
            "draki",
            "build",
            "--codegen-only",
            "--release",
        ])))
        .expect("cargo draki build parses");

        match (direct.command, via_cargo.command) {
            (
                Commands::Build {
                    config: c1,
                    engine: e1,
                    all_engines: ae1,
                    codegen_only: co1,
                    release: r1,
                    devtools: dt1,
                },
                Commands::Build {
                    config: c2,
                    engine: e2,
                    all_engines: ae2,
                    codegen_only: co2,
                    release: r2,
                    devtools: dt2,
                },
            ) => {
                assert_eq!(c1, c2);
                assert_eq!(e1, e2);
                assert_eq!(ae1, ae2);
                assert_eq!(co1, co2);
                assert_eq!(r1, r2);
                assert_eq!(dt1, dt2);
                assert_eq!(e1, None);
                assert!(!ae1);
                assert!(co1);
                assert!(r1);
                assert!(!dt1);
            }
            _ => panic!("expected Build subcommand"),
        }
    }

    #[test]
    fn sync_visible_alias_update_parses() {
        let parsed = Cli::try_parse_from(normalize_argv(os_args(&[
            "cargo-draki",
            "draki",
            "update",
            "--dry-run",
        ])))
        .expect("`draki update` alias should parse");

        assert!(matches!(
            parsed.command,
            Commands::Sync { dry_run: true, .. }
        ));
    }

    #[test]
    fn normalize_argv_handles_empty_case_insensitive_and_trailing_draki_arg() {
        assert_eq!(
            normalize_argv(Vec::<OsString>::new()),
            Vec::<OsString>::new()
        );
        assert_eq!(
            normalize_argv(os_args(&["cargo-draki"])),
            os_args(&["cargo-draki"])
        );
        assert_eq!(
            normalize_argv(os_args(&["CARGO-DRAKI.EXE", "draki", "init", "draki"])),
            os_args(&["CARGO-DRAKI.EXE", "init", "draki"])
        );
    }

    #[test]
    fn clap_rejects_missing_add_packages_and_unknown_engine() {
        let missing_add = Cli::try_parse_from(normalize_argv(os_args(&["draki", "add"])))
            .expect_err("`draki add` without packages must fail");
        assert_eq!(
            missing_add.kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );

        for invalid in ["gtk", "tui"] {
            let unknown_engine = Cli::try_parse_from(normalize_argv(os_args(&[
                "draki", "init", "app", "--engine", invalid,
            ])))
            .expect_err("unknown engine must fail");
            assert_eq!(unknown_engine.kind(), clap::error::ErrorKind::InvalidValue);
        }

        let unknown_bundle = Cli::try_parse_from(normalize_argv(os_args(&[
            "draki",
            "bundle",
            "--bundles",
            "bogus",
        ])))
        .expect_err("unknown bundle format must fail");
        assert_eq!(unknown_bundle.kind(), clap::error::ErrorKind::InvalidValue);
    }

    #[test]
    fn parses_targets_and_bundle_subcommands_via_draki_and_cargo_draki() {
        let targets_cli = Cli::try_parse_from(normalize_argv(os_args(&[
            "cargo-draki",
            "draki",
            "targets",
            "--engine",
            "gpui",
            "--json",
        ])))
        .expect("`cargo draki targets` should parse");

        assert!(matches!(
            targets_cli.command,
            Commands::Targets {
                engine: Some(crate::config::Engine::Gpui),
                json: true
            }
        ));

        let bundle_cli = Cli::try_parse_from(normalize_argv(os_args(&[
            "cargo-draki",
            "draki",
            "bundle",
            "--engine",
            "gpui",
            "--target",
            "x86_64-pc-windows-msvc",
            "--bundles",
            "zip,nsis",
            "--runner",
            "cargo-xwin",
            "--no-sign",
            "--updater",
            "--dry-run",
        ])))
        .expect("`cargo draki bundle` should parse");

        match bundle_cli.command {
            Commands::Bundle {
                engine,
                target,
                bundles,
                runner,
                no_sign,
                updater,
                dry_run,
                ..
            } => {
                assert_eq!(engine, Some(crate::config::Engine::Gpui));
                assert_eq!(target.as_deref(), Some("x86_64-pc-windows-msvc"));
                assert_eq!(
                    bundles,
                    Some(vec![
                        crate::cli::CliBundleFormat::PortableZip,
                        crate::cli::CliBundleFormat::Nsis,
                    ])
                );
                assert_eq!(runner, crate::bundle::CliBuildRunner::CargoXwin);
                assert!(no_sign);
                assert!(updater);
                assert!(dry_run);
            }
            _ => panic!("expected Bundle subcommand"),
        }
    }
}
