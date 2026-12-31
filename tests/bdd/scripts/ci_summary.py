#!/usr/bin/env python3
"""Render a Markdown summary table of BDD results and video counts for GitHub Actions."""

from __future__ import annotations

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
    preferred_order = ("iced", "gpui", "web")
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


def main() -> int:
    results_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("tests/bdd/.tmp/results.json")
    platform_label = sys.argv[2] if len(sys.argv) > 2 else os.environ.get("RUNNER_OS", "local")
    md = build_summary(results_path, platform_label)
    print(md)
    summary_file = os.environ.get("GITHUB_STEP_SUMMARY", "").strip()
    if summary_file:
        with Path(summary_file).open("a", encoding="utf-8") as fh:
            fh.write(md)
    return 0


if __name__ == "__main__":
    sys.exit(main())
