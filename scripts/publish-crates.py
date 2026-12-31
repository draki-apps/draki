#!/usr/bin/env python3
"""Idempotent, resumable workspace publisher for crates.io.

Queries crates.io's sparse index before each attempt and passes `--exclude` for
any workspace crate whose current version is already published, so partial
failures (transient 500s or rate limits) resume cleanly on retry or manual
re-run.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
import urllib.error
import urllib.request


def sparse_index_url(crate_name: str) -> str:
    lower = crate_name.lower()
    length = len(lower)
    if length == 1:
        path = f"1/{lower}"
    elif length == 2:
        path = f"2/{lower}"
    elif length == 3:
        path = f"3/{lower[0]}/{lower}"
    else:
        path = f"{lower[:2]}/{lower[2:4]}/{lower}"
    return f"https://index.crates.io/{path}"


def is_published_on_crates_io(crate_name: str, version: str) -> bool:
    url = sparse_index_url(crate_name)
    req = urllib.request.Request(
        url,
        headers={
            "User-Agent": "draki-publish-crates (https://github.com/draki-apps/draki)",
            "Cache-Control": "no-cache",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            body = resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as err:
        if err.code == 404:
            return False
        print(
            f"[publish-crates] warning: HTTP {err.code} checking {crate_name}@{version}; assuming unpublished",
            file=sys.stderr,
        )
        return False
    except Exception as err:  # noqa: BLE001
        print(
            f"[publish-crates] warning: failed checking {crate_name}@{version}: {err}; assuming unpublished",
            file=sys.stderr,
        )
        return False

    for line in body.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            entry = json.loads(line)
        except json.JSONDecodeError:
            continue
        if entry.get("vers") == version:
            return True
    return False


def publishable_workspace_crates() -> list[tuple[str, str]]:
    raw = subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        text=True,
    )
    meta = json.loads(raw)
    crates: list[tuple[str, str]] = []
    for pkg in meta.get("packages", []):
        publish = pkg.get("publish")
        if publish is None or (isinstance(publish, list) and "crates-io" in publish):
            crates.append((pkg["name"], pkg["version"]))
    return sorted(crates)


def partition_published(crates: list[tuple[str, str]]) -> tuple[list[str], list[str]]:
    published: list[str] = []
    remaining: list[str] = []
    for name, version in crates:
        if is_published_on_crates_io(name, version):
            published.append(name)
        else:
            remaining.append(name)
    return published, remaining


def build_cargo_command(excluded: list[str], dry_run: bool) -> list[str]:
    cmd = ["cargo", "publish", "--workspace"]
    for name in excluded:
        cmd.extend(["--exclude", name])
    if dry_run:
        cmd.append("--dry-run")
    return cmd


def main() -> int:
    parser = argparse.ArgumentParser(description="Idempotent cargo workspace publisher")
    parser.add_argument("--dry-run", action="store_true", help="Pass --dry-run to cargo publish")
    parser.add_argument("--check-only", action="store_true", help="Print published/remaining crates and exit")
    parser.add_argument("--attempts", type=int, default=1, help="Number of publish attempts")
    parser.add_argument("--retry-delay", type=int, default=60, help="Seconds to wait between retries")
    args = parser.parse_args()

    crates = publishable_workspace_crates()
    attempts = 1 if (args.dry_run or args.check_only) else max(1, args.attempts)

    for attempt in range(1, attempts + 1):
        published, remaining = partition_published(crates)
        print(
            f"[publish-crates] attempt {attempt}/{attempts}: "
            f"{len(published)} already published, {len(remaining)} remaining",
            flush=True,
        )
        if published:
            print(f"[publish-crates] skipping published: {', '.join(published)}", flush=True)
        if not remaining:
            print("[publish-crates] all publishable workspace crates are already on crates.io", flush=True)
            return 0
        print(f"[publish-crates] publishing: {', '.join(remaining)}", flush=True)
        if args.check_only:
            return 0

        cmd = build_cargo_command(published, dry_run=args.dry_run)
        print(f"[publish-crates] running: {' '.join(cmd)}", flush=True)
        result = subprocess.run(cmd, check=False)
        if result.returncode == 0:
            return 0

        if attempt == attempts:
            print(f"::error::cargo publish --workspace failed after {attempts} attempt(s)", flush=True)
            return result.returncode

        print(
            f"[publish-crates] publish failed (exit {result.returncode}); "
            f"re-checking crates.io index and retrying in {args.retry_delay}s...",
            flush=True,
        )
        time.sleep(args.retry_delay)

    return 1


if __name__ == "__main__":
    raise SystemExit(main())
