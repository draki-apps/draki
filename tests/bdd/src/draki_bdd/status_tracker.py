"""Maintain tests/bdd/BDD_STATUS.md keyed by (feature_path, scenario_name)."""

from __future__ import annotations

import datetime
import re
from pathlib import Path

from . import config

STATUS_PATH = config.BDD_ROOT / "BDD_STATUS.md"


def parse_existing_statuses(path: Path) -> dict[tuple[str, str], dict[str, str]]:
    """Read previously recorded statuses keyed by (feature, scenario)."""
    if not path.exists():
        return {}
    out: dict[tuple[str, str], dict[str, str]] = {}
    row_re = re.compile(
        r"^\|\s*\d+\s*\|\s*`([^`]+)`\s*\|\s*(.+?)\s*\|\s*(\[.\]|-)\s*\|\s*(\[.\]|-)\s*\|$"
    )
    for line in path.read_text(encoding="utf-8").splitlines():
        m = row_re.match(line.strip())
        if not m:
            continue
        feat, scen, iced_val, gpui_val = m.groups()
        out[(feat.strip(), scen.strip())] = {"iced": iced_val.strip(), "gpui": gpui_val.strip()}
    return out


def discover_scenarios(
    features_dir: Path,
    *,
    required_tag: str | None = None,
) -> list[tuple[str, str, set[str]]]:
    """Discover every scenario and its effective tags across all .feature files."""
    found: list[tuple[str, str, set[str]]] = []
    for feat_file in sorted(features_dir.glob("*.feature")):
        rel = f"features/{feat_file.name}"
        feature_tags: set[str] = set()
        pending_tags: set[str] = set()
        seen_feature = False
        for raw_line in feat_file.read_text(encoding="utf-8").splitlines():
            line = raw_line.strip()
            if not line or line.startswith("#"):
                continue
            if line.startswith("@"):
                tags = {tok.lstrip("@") for tok in line.split() if tok.startswith("@")}
                if not seen_feature:
                    feature_tags |= tags
                else:
                    pending_tags |= tags
                continue
            if line.startswith("Feature:"):
                seen_feature = True
                continue
            if line.startswith("Scenario:") or line.startswith("Scenario Outline:"):
                name = line.split(":", 1)[1].strip()
                effective = feature_tags | pending_tags
                if required_tag is None or required_tag in effective:
                    found.append((rel, name, effective))
                pending_tags = set()
    return found


def update_status_file(
    *,
    engine: str,
    executed: dict[tuple[str, str], bool],
    summary_note: str,
    status_path: Path = STATUS_PATH,
    features_dir: Path | None = None,
) -> Path:
    """Refresh BDD_STATUS.md after any full or targeted BDD run."""
    features_dir = features_dir or (config.BDD_ROOT / "features")
    existing = parse_existing_statuses(status_path)
    all_discovered = discover_scenarios(features_dir)
    showcase_only = [item for item in all_discovered if "showcase" in item[2]]
    discovered = showcase_only if showcase_only else all_discovered

    today = datetime.date.today().isoformat()
    iced_active = 0
    gpui_active = 0
    rows: list[str] = []

    for idx, (feat, scen, tags) in enumerate(discovered, start=1):
        prev = existing.get((feat, scen), {})
        cells: dict[str, str] = {}
        for eng in ("iced", "gpui"):
            tagged = eng in tags and f"skip-{eng}" not in tags
            if not tagged:
                cells[eng] = "-"
                continue
            if eng == "iced":
                iced_active += 1
            else:
                gpui_active += 1
            if eng == engine and (feat, scen) in executed:
                cells[eng] = "[x]" if executed[(feat, scen)] else "[ ]"
            else:
                cells[eng] = prev.get(eng, "[?]")
                if cells[eng] == "-":
                    cells[eng] = "[?]"
        rows.append(f"| {idx:<3} | `{feat}` | {scen} | {cells['iced']} | {cells['gpui']} |")

    lines = [
        "# Draki BDD Tracker",
        "",
        f"Last updated: {today}",
        "",
        f"Latest run: {summary_note}",
        "",
        "Stable key: **feature path + scenario name** (line numbers omitted).",
        "",
        "Legend: `[x]` passed · `[ ]` failing · `[?]` tagged, not run yet · `-` not tagged for engine",
        "",
        f"Scenarios: {len(discovered)} total · iced {iced_active} active · gpui {gpui_active} active",
        "",
        "| #   | Feature | Scenario | iced | gpui |",
        "| --- | ------- | -------- | ---- | ---- |",
        *rows,
        "",
    ]
    status_path.write_text("\n".join(lines), encoding="utf-8")
    return status_path
