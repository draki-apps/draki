#!/usr/bin/env python3
"""Render a Markdown summary of BDD results for GitHub Actions and verify recorded videos.

Usage:
    ci_summary.py [results.json] [label] [--verify-videos] [--artifacts-dir DIR]

With `--verify-videos` the process exits non-zero unless `results.json` lists at least one
executed scenario, no scenario failed, and every executed scenario has a non-empty `.mp4`
on disk (paths in `video_rel` resolve against `--artifacts-dir`, default: `results.json` dir).
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path


def build_summary(results_path: Path, platform_label: str) -> str:
    if not results_path.is_file():
        return f"### BDD Showcase ({platform_label})\n\nNo `results.json` produced.\n"

    data = json.loads(results_path.read_text(encoding="utf-8"))
    rows_all = list(data.values()) if isinstance(data, dict) else data
    if not isinstance(rows_all, list) or not rows_all:
        return f"### BDD Showcase ({platform_label})\n\nEmpty `results.json`.\n"

    by_engine: dict[str, list[dict[str, object]]] = {}
    for entry in rows_all:
        if not isinstance(entry, dict):
            continue
        eng = str(entry.get("engine", "unknown"))
        by_engine.setdefault(eng, []).append(entry)

    lines = [
        f"### BDD Showcase ({platform_label})",
        "",
        "| Engine | Passed | Failed | Videos | Total Frames | Total Duration |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    preferred_order = ("iced", "gpui")
    ordered_engines = [eng for eng in preferred_order if eng in by_engine] + sorted(
        eng for eng in by_engine if eng not in preferred_order
    )
    for eng in ordered_engines:
        rows = by_engine[eng]
        passed = sum(1 for r in rows if r.get("passed"))
        failed = len(rows) - passed
        videos = sum(1 for r in rows if r.get("video_rel"))
        frames = sum(int(r.get("frame_count", 0) or 0) for r in rows)
        dur = sum(float(r.get("duration_s", 0.0) or 0.0) for r in rows)
        lines.append(
            f"| `{eng}` | {passed}/{len(rows)} | {failed} | {videos} | {frames} | {dur:.1f}s |"
        )

    failures = [r for r in rows_all if isinstance(r, dict) and not r.get("passed")]
    if failures:
        lines.extend(["", "#### Failures", ""])
        for row in failures:
            eng = row.get("engine", "?")
            scen = row.get("scenario", "?")
            err = str(row.get("error", "") or "").splitlines()
            headline = err[0] if err else "unknown failure"
            lines.append(f"- **[{eng}]** {scen}: `{headline}`")

    lines.append("")
    return "\n".join(lines)


def _load_rows(results_path: Path) -> list[dict[str, object]]:
    data = json.loads(results_path.read_text(encoding="utf-8"))
    rows = list(data.values()) if isinstance(data, dict) else data
    if not isinstance(rows, list):
        return []
    return [row for row in rows if isinstance(row, dict)]


def verify_videos(results_path: Path, artifacts_dir: Path | None = None) -> list[str]:
    """Return human-readable problems (empty list means every executed scenario is verified)."""
    if not results_path.is_file():
        return [f"results.json not found at {results_path}"]
    root = artifacts_dir if artifacts_dir is not None else results_path.parent
    try:
        rows = _load_rows(results_path)
    except (OSError, ValueError) as err:
        return [f"results.json could not be parsed: {err}"]
    if not rows:
        return ["results.json contains no executed scenarios"]

    problems: list[str] = []
    for row in rows:
        ident = f"[{row.get('engine', '?')}] {row.get('feature', '?')} :: {row.get('scenario', '?')}"
        if not row.get("passed"):
            headline = (str(row.get("error") or "").splitlines() or ["scenario failed"])[0]
            problems.append(f"{ident}: scenario failed ({headline})")
        video_rel = row.get("video_rel")
        if not video_rel:
            problems.append(f"{ident}: no video recorded")
            continue
        video = Path(str(video_rel))
        if not video.is_absolute():
            video = root / video
        if video.suffix.lower() != ".mp4":
            problems.append(f"{ident}: video is not an .mp4 ({video})")
        elif not video.is_file():
            problems.append(f"{ident}: video file missing on disk ({video})")
        elif video.stat().st_size <= 0:
            problems.append(f"{ident}: video file is empty ({video})")
    return problems


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("results", nargs="?", default="tests/bdd/.tmp/results.json")
    parser.add_argument("label", nargs="?", default=os.environ.get("RUNNER_OS", "local"))
    parser.add_argument("--verify-videos", action="store_true")
    parser.add_argument("--artifacts-dir", default=None)
    args = parser.parse_args(argv)

    results_path = Path(args.results)
    md = build_summary(results_path, args.label)
    print(md)
    summary_file = os.environ.get("GITHUB_STEP_SUMMARY", "").strip()
    if summary_file:
        with Path(summary_file).open("a", encoding="utf-8") as fh:
            fh.write(md)

    if not args.verify_videos:
        return 0

    artifacts_dir = Path(args.artifacts_dir) if args.artifacts_dir else None
    problems = verify_videos(results_path, artifacts_dir)
    if problems:
        print(f"BDD video verification FAILED ({args.label}):", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1
    rows = _load_rows(results_path)
    print(f"BDD video verification passed ({args.label}): {len(rows)} scenarios, all with non-empty MP4")
    return 0


if __name__ == "__main__":
    sys.exit(main())
