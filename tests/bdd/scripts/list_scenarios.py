#!/usr/bin/env python3
"""List Behave BDD scenario locations (`feature:line  # title`) from feature files."""

from __future__ import annotations

import argparse
from pathlib import Path

BDD_ROOT = Path(__file__).resolve().parents[1]


def emit_feature(feature: Path, *, required_tag: str | None = None) -> None:
    feature_tags: set[str] = set()
    pending_tags: set[str] = set()
    seen_feature = False
    for line_number, raw_line in enumerate(
        feature.read_text(encoding="utf-8").splitlines(), start=1
    ):
        stripped = raw_line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped.startswith("@"):
            tags = {tok.lstrip("@") for tok in stripped.split() if tok.startswith("@")}
            if not seen_feature:
                feature_tags |= tags
            else:
                pending_tags |= tags
            continue
        if stripped.startswith("Feature:"):
            seen_feature = True
            continue
        if stripped.startswith("Scenario:") or stripped.startswith("Scenario Outline:"):
            effective = feature_tags | pending_tags
            pending_tags = set()
            if "skip" in effective:
                continue
            if required_tag is not None and required_tag not in effective:
                continue
            rel = feature.relative_to(BDD_ROOT).as_posix()
            title = stripped.split(":", 1)[1].strip()
            print(f"{rel}:{line_number}  # {title}")
            continue
        pending_tags = set()


def main() -> int:
    parser = argparse.ArgumentParser(description="List Draki BDD scenario locations.")
    parser.add_argument(
        "--tag",
        default=None,
        help="Optional tag filter (e.g. showcase, devtools, multi-window, iced, gpui, web)",
    )
    args = parser.parse_args()
    for feature in sorted((BDD_ROOT / "features").glob("*.feature")):
        emit_feature(feature, required_tag=args.tag)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
