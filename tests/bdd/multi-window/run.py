#!/usr/bin/env python3
"""Run multi-window plugin X11 Behave BDD tests on Linux or inside draki-bdd:latest Docker."""

from __future__ import annotations

import argparse
import os
import platform
import shlex
import subprocess
import sys
from pathlib import Path

SUITE_ROOT = Path(__file__).resolve().parent
REPO_ROOT = SUITE_ROOT.parents[2]
DOCKER_IMAGE = os.environ.get("DRAKI_BDD_IMAGE", "draki-bdd:latest")
TARGET_VOLUME = os.environ.get("DRAKI_BDD_TARGET_VOLUME", "draki-mw-bdd-target")


def run_host_codegen(engine: str) -> None:
    example_dir = "multi-window-iced" if engine == "iced" else "multi-window-gpui"
    cfg = REPO_ROOT / "examples" / example_dir / "draki.json"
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
        "--config",
        str(cfg),
    ]
    print(f"[draki-mw-bdd] Codegen ({engine}): {' '.join(cmd)}", flush=True)
    subprocess.run(cmd, cwd=REPO_ROOT, check=True)


def run_engine_docker(engine: str, *, build: bool, behave_args: list[str]) -> int:
    pkg = "multi-window-iced" if engine == "iced" else "multi-window-gpui"
    inner_cmds: list[str] = ["set -euo pipefail"]
    if build:
        inner_cmds.append(f"echo '[draki-mw-bdd] Building {pkg} inside Linux container...'")
        inner_cmds.append(shlex.join(["cargo", "build", "-p", pkg]))
    full_behave = ["behave", f"--tags={engine}", *behave_args]
    inner_cmds.append("cd /workspace/tests/bdd/multi-window")
    inner_cmds.append(f"echo '[draki-mw-bdd] Running: {shlex.join(full_behave)}'")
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
        f"{TARGET_VOLUME}:/workspace/target-linux",
        "-e",
        "CARGO_TARGET_DIR=/workspace/target-linux",
        "-e",
        f"DRAKI_BDD_ENGINE={engine}",
        "-e",
        f"DRAKI_BDD_ICED_BACKEND={os.environ.get('DRAKI_BDD_ICED_BACKEND', 'tiny-skia')}",
        DOCKER_IMAGE,
        "bash",
        "-c",
        " && ".join(inner_cmds),
    ]
    return subprocess.run(docker_cmd).returncode


def run_engine_native(engine: str, *, build: bool, behave_args: list[str]) -> int:
    pkg = "multi-window-iced" if engine == "iced" else "multi-window-gpui"
    if build:
        subprocess.run(["cargo", "build", "-p", pkg], cwd=REPO_ROOT, check=True)
    env = dict(os.environ)
    env["DRAKI_BDD_ENGINE"] = engine
    return subprocess.run(
        ["behave", f"--tags={engine}", *behave_args],
        cwd=SUITE_ROOT,
        env=env,
    ).returncode


def main() -> int:
    parser = argparse.ArgumentParser(description="Run multi-window plugin BDD suite.")
    parser.add_argument("--engine", choices=["iced", "gpui", "both"], default="both")
    parser.add_argument("--skip-codegen", action="store_true")
    parser.add_argument("--skip-build", action="store_true")
    parser.add_argument("--native", action="store_true")
    args, behave_args = parser.parse_known_args()

    engines = ["iced", "gpui"] if args.engine == "both" else [args.engine]
    for engine in engines:
        if not args.skip_codegen:
            run_host_codegen(engine)
        rc = (
            run_engine_native(engine, build=not args.skip_build, behave_args=behave_args)
            if args.native and platform.system() == "Linux"
            else run_engine_docker(engine, build=not args.skip_build, behave_args=behave_args)
        )
        if rc != 0:
            return rc
    return 0


if __name__ == "__main__":
    sys.exit(main())
