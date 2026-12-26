#!/usr/bin/env python3
"""Run Draki BDD suites natively (Linux/macOS/Windows) or inside the Linux Docker container."""

from __future__ import annotations

import argparse
import os
import platform
import shlex
import subprocess
import sys
from pathlib import Path

BDD_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = BDD_ROOT.parents[1]
DOCKER_IMAGE = os.environ.get("DRAKI_BDD_IMAGE", "draki-bdd:latest")


def run_host_codegen(engine: str) -> None:
    """Compile TSX -> Rust with --devtools enabled for the target showcase example."""
    example_dir = "showcase-iced" if engine == "iced" else "showcase-gpui"
    cfg = REPO_ROOT / "examples" / example_dir / "draki.json"
    if not cfg.is_file():
        raise FileNotFoundError(f"Showcase config not found: {cfg}")
    cmd = [
        "cargo",
        "run",
        "-p",
        "draki-cli",
        "--bin",
        "draki",
        "--",
        "build",
        "--codegen-only",
        "--devtools",
        "--config",
        str(cfg),
    ]
    print(f"[draki-bdd] Codegen ({engine}): {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=REPO_ROOT, check=True)


def run_native(
    *,
    engine: str,
    build: bool,
    behave_args: list[str],
) -> int:
    """Build (optional) and run Behave natively on Linux, macOS, or Windows."""
    pkg = "showcase-iced" if engine == "iced" else "showcase-gpui"
    if build:
        cmd = ["cargo", "build", "-p", pkg]
        if engine == "iced":
            cmd += ["--features", "draki-iced-core/devtools"]
        print(f"[draki-bdd] Building {pkg} natively ({platform.system()})...", flush=True)
        subprocess.run(cmd, cwd=REPO_ROOT, check=True)

    env = dict(os.environ)
    env["DRAKI_BDD_ENGINE"] = engine
    src_path = str(BDD_ROOT / "src")
    prev_py = env.get("PYTHONPATH", "")
    env["PYTHONPATH"] = f"{src_path}{os.pathsep}{prev_py}" if prev_py else src_path

    behave_cmd = [
        sys.executable,
        "-m",
        "behave",
        "--tags=showcase",
        f"--tags={engine}",
        f"--tags=-skip-{engine}",
        "--tags=-skip",
        *behave_args,
    ]

    if platform.system() == "Linux" and not env.get("DISPLAY"):
        xvfb_wrapper = BDD_ROOT / "docker" / "xvfb-run-bdd.sh"
        run_cmd = ["bash", str(xvfb_wrapper), *behave_cmd]
    else:
        run_cmd = behave_cmd

    print(f"[draki-bdd] Running natively ({platform.system()}): {' '.join(run_cmd)}", flush=True)
    return subprocess.run(run_cmd, cwd=BDD_ROOT, env=env).returncode


def run_in_docker(
    *,
    engine: str,
    build: bool,
    behave_args: list[str],
) -> int:
    pkg = "showcase-iced" if engine == "iced" else "showcase-gpui"
    cargo_features = ["--features", "draki-iced-core/devtools"] if engine == "iced" else []

    inner_cmds: list[str] = ["set -euo pipefail"]
    if build:
        build_cmd = ["cargo", "build", "-p", pkg, *cargo_features]
        inner_cmds.append(f"echo '[draki-bdd] Building {pkg} inside Linux container...'")
        inner_cmds.append(shlex.join(build_cmd))

    full_behave = [
        "behave",
        "--tags=showcase",
        f"--tags={engine}",
        f"--tags=-skip-{engine}",
        "--tags=-skip",
        *behave_args,
    ]
    inner_cmds.append("cd /workspace/tests/bdd")
    inner_cmds.append(f"echo '[draki-bdd] Running: {shlex.join(full_behave)}'")
    inner_cmds.append(shlex.join(full_behave))

    docker_cmd = [
        "docker",
        "run",
        "--rm",
        "--shm-size=1g",
        "-v",
        f"{REPO_ROOT}:/workspace",
        "-v",
        "draki-bdd-cargo-registry:/usr/local/cargo/registry",
        "-v",
        "draki-bdd-cargo-git:/usr/local/cargo/git",
        "-v",
        "draki-bdd-target:/workspace/target-linux",
        "-e",
        "CARGO_TARGET_DIR=/workspace/target-linux",
        "-e",
        f"DRAKI_BDD_ENGINE={engine}",
        "-e",
        "PYTHONPATH=/workspace/tests/bdd/src",
        "-e",
        f"DRAKI_BDD_FPS={os.environ.get('DRAKI_BDD_FPS', '15')}",
        "-e",
        f"DRAKI_BDD_ICED_BACKEND={os.environ.get('DRAKI_BDD_ICED_BACKEND', 'wgpu')}",
        DOCKER_IMAGE,
        "bash",
        "-c",
        " && ".join(inner_cmds),
    ]
    proc = subprocess.run(docker_cmd)
    return proc.returncode


def main() -> int:
    parser = argparse.ArgumentParser(description="Run Draki BDD suite for Iced or GPUI.")
    parser.add_argument("--engine", choices=["iced", "gpui"], required=True)
    parser.add_argument("--skip-codegen", action="store_true")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument(
        "--native",
        action="store_true",
        help="Run natively on the current OS (Linux, macOS, or Windows) without Docker",
    )
    parser.add_argument(
        "--docker",
        action="store_true",
        help="Force execution inside the Linux Docker container",
    )
    args, behave_args = parser.parse_known_args()

    if not args.skip_codegen:
        run_host_codegen(args.engine)

    is_ci = os.environ.get("CI", "").strip().lower() in ("1", "true", "yes")
    use_native = args.native or (not args.docker and (is_ci or platform.system() == "Windows"))

    if use_native:
        return run_native(engine=args.engine, build=not args.skip_build, behave_args=behave_args)

    return run_in_docker(engine=args.engine, build=not args.skip_build, behave_args=behave_args)


if __name__ == "__main__":
    sys.exit(main())
