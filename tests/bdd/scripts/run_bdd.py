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


def _resolve_python() -> str:
    venv_py = (
        BDD_ROOT / ".venv" / "Scripts" / "python.exe"
        if platform.system() == "Windows"
        else BDD_ROOT / ".venv" / "bin" / "python"
    )
    if venv_py.is_file():
        return str(venv_py)
    return sys.executable


def _build_behave_env(engine: str) -> dict[str, str]:
    env = dict(os.environ)
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    env["DRAKI_BDD_ENGINE"] = engine
    src_path = str(BDD_ROOT / "src")
    prev_py = env.get("PYTHONPATH", "")
    env["PYTHONPATH"] = f"{src_path}{os.pathsep}{prev_py}" if prev_py else src_path
    return env


def _suite_behave_tags(suite: str, engine: str) -> list[str]:
    if suite == "multi-window":
        return [
            "--tags=multi-window",
            f"--tags={engine}",
            f"--tags=-skip-{engine}",
            "--tags=-skip",
        ]
    if suite == "devtools":
        return [
            "--tags=devtools",
            f"--tags={engine}",
            f"--tags=-skip-{engine}",
            "--tags=-skip",
        ]
    if suite == "all":
        return [
            "--tags=showcase,multi-window",
            f"--tags={engine}",
            f"--tags=-skip-{engine}",
            "--tags=-skip",
        ]
    return [
        "--tags=showcase",
        f"--tags={engine}",
        f"--tags=-skip-{engine}",
        "--tags=-skip",
    ]


def _target_examples(suite: str, engine: str) -> list[str]:
    if engine == "web":
        return ["showcase-web"]
    if suite == "multi-window":
        return [f"multi-window-{engine}"]
    if suite in ("all", "devtools"):
        return [f"showcase-{engine}", f"multi-window-{engine}"]
    return [f"showcase-{engine}"]


def run_host_codegen(engine: str, *, suite: str = "showcase") -> None:
    """Compile TSX -> Rust with --devtools enabled for the target native example(s)."""
    for example_dir in _target_examples(suite, engine):
        cfg = REPO_ROOT / "examples" / example_dir / "draki.json"
        if not cfg.is_file():
            raise FileNotFoundError(f"Example config not found: {cfg}")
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
        print(f"[draki-bdd] Codegen ({example_dir}): {' '.join(cmd)}", flush=True)
        subprocess.run(cmd, cwd=REPO_ROOT, check=True)


def run_web(
    *,
    build: bool,
    suite: str,
    behave_args: list[str],
) -> int:
    """Build (optional) and run headless Playwright Web WASM Behave scenarios natively."""
    if suite == "multi-window":
        raise ValueError("multi-window suite applies only to native engines (iced, gpui)")
    if build:
        build_script = REPO_ROOT / "scripts" / "build-web-showcase.sh"
        if not build_script.is_file():
            raise FileNotFoundError(f"Web showcase build script not found: {build_script}")
        print(f"[draki-bdd] Building web showcase via {build_script}...", flush=True)
        subprocess.run(["bash", str(build_script)], cwd=REPO_ROOT, check=True)

    env = _build_behave_env("web")
    behave_cmd = [
        _resolve_python(),
        "-m",
        "behave",
        *_suite_behave_tags(suite, "web"),
        *behave_args,
    ]
    print(f"[draki-bdd] Running web suite ({platform.system()}): {' '.join(behave_cmd)}", flush=True)
    return subprocess.run(behave_cmd, cwd=BDD_ROOT, env=env).returncode


def run_native(
    *,
    engine: str,
    build: bool,
    suite: str,
    behave_args: list[str],
) -> int:
    """Build (optional) and run Behave natively on Linux, macOS, or Windows."""
    if engine == "web":
        return run_web(build=build, suite=suite, behave_args=behave_args)

    packages = _target_examples(suite, engine)
    if build:
        cmd = ["cargo", "build"]
        for pkg in packages:
            cmd += ["-p", pkg]
        if engine == "iced":
            cmd += ["--features", "draki-iced-core/devtools"]
        print(f"[draki-bdd] Building {', '.join(packages)} natively ({platform.system()})...", flush=True)
        subprocess.run(cmd, cwd=REPO_ROOT, check=True)

    env = _build_behave_env(engine)

    behave_cmd = [
        _resolve_python(),
        "-m",
        "behave",
        *_suite_behave_tags(suite, engine),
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
    suite: str,
    behave_args: list[str],
) -> int:
    packages = _target_examples(suite, engine)
    cargo_features = ["--features", "draki-iced-core/devtools"] if engine == "iced" else []

    inner_cmds: list[str] = ["set -euo pipefail"]
    if build:
        build_cmd = ["cargo", "build"]
        for pkg in packages:
            build_cmd += ["-p", pkg]
        build_cmd += cargo_features
        inner_cmds.append(f"echo '[draki-bdd] Building {', '.join(packages)} inside Linux container...'")
        inner_cmds.append(shlex.join(build_cmd))

    full_behave = [
        "behave",
        *_suite_behave_tags(suite, engine),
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
        "PYTHONUTF8=1",
        "-e",
        "PYTHONIOENCODING=utf-8",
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
    parser = argparse.ArgumentParser(description="Run Draki BDD suite for Iced, GPUI, or Web.")
    parser.add_argument("--engine", choices=["iced", "gpui", "web"], required=True)
    parser.add_argument(
        "--suite",
        choices=["showcase", "devtools", "multi-window", "all"],
        default="showcase",
        help="BDD suite selector (default: showcase)",
    )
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

    if args.engine == "web":
        return run_web(build=not args.skip_build, suite=args.suite, behave_args=behave_args)

    if not args.skip_codegen:
        run_host_codegen(args.engine, suite=args.suite)

    is_ci = os.environ.get("CI", "").strip().lower() in ("1", "true", "yes")
    use_native = args.native or (not args.docker and (is_ci or platform.system() == "Windows"))

    if use_native:
        return run_native(
            engine=args.engine,
            build=not args.skip_build,
            suite=args.suite,
            behave_args=behave_args,
        )

    return run_in_docker(
        engine=args.engine,
        build=not args.skip_build,
        suite=args.suite,
        behave_args=behave_args,
    )


if __name__ == "__main__":
    sys.exit(main())
