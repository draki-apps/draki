use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");

    println!("cargo:rerun-if-changed=draki.config.ts");
    println!("cargo:rerun-if-changed=app");
    if manifest_dir.join("components").exists() {
        println!("cargo:rerun-if-changed=components");
    }
    for pkg in ["core", "iced-core", "ui"] {
        println!(
            "cargo:rerun-if-changed={}",
            workspace_root.join("packages").join(pkg).join("src").display()
        );
    }

    let tsx_bin = workspace_root.join("node_modules/.bin/tsx");
    let cli_script = workspace_root.join("packages/core/src/cli.ts");

    let mut cmd = if tsx_bin.is_file() {
        Command::new(tsx_bin)
    } else {
        let mut c = Command::new("pnpm");
        c.arg("exec").arg("tsx");
        c
    };

    let status = cmd
        .arg(cli_script)
        .arg("build")
        .current_dir(&manifest_dir)
        .status()
        .expect("failed to invoke `draki build` via tsx");

    assert!(status.success(), "`draki build` failed with exit {status}");
}
