"""Artifact archiving (videos, traces, screenshots, logs) and HTML video review gallery."""

from __future__ import annotations

import html
import json
import os
from dataclasses import asdict, dataclass
from pathlib import Path

ENGINES = ("iced", "gpui")
VIDEOS_DIR = "videos"
TRACES_DIR = "traces"
MOCK_IO_DIR = "mock-io"
MOCK_IO_SEED_FILE = "seed.json"
MOCK_IO_JOURNAL_FILE = "journal.jsonl"
SUCCESS_SUBDIR = "success"
FAILED_SUBDIR = "failed"
MANIFEST_FILE = "results.json"
REVIEW_HTML = "review.html"


def scenario_slug(name: str) -> str:
    return "".join(c if c.isalnum() or c in "-_" else "_" for c in name)[:80]


@dataclass
class ScenarioRecord:
    feature: str
    scenario: str
    engine: str
    passed: bool
    duration_s: float
    frame_count: int
    click_count: int
    event_count: int
    video_rel: str | None
    trace_rel: str | None
    screenshot_rel: str | None
    log_rel: str | None
    error: str | None = None


class ScenarioArtifacts:
    """Manages per-scenario video, trace, screenshot, and log paths under `.tmp/`."""

    def __init__(self, root: Path, *, feature: str, scenario: str, engine: str) -> None:
        self.root = root
        self.feature = feature
        self.scenario = scenario
        self.engine = engine
        self.slug = f"{scenario_slug(scenario)}__{engine}"

    def log_path(self) -> Path:
        path = self.root / "logs" / f"{self.slug}.log"
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def screenshot_path(self) -> Path:
        path = self.root / f"failure_{self.slug}.png"
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def video_path(self, *, passed: bool, ext: str = ".mp4") -> Path:
        sub = SUCCESS_SUBDIR if passed else FAILED_SUBDIR
        suffix = ext if ext.startswith(".") else f".{ext}"
        path = self.root / VIDEOS_DIR / sub / f"{self.slug}{suffix}"
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def trace_path(self, *, passed: bool) -> Path:
        sub = SUCCESS_SUBDIR if passed else FAILED_SUBDIR
        path = self.root / TRACES_DIR / sub / f"{self.slug}.draki-trace.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        return path

    def mock_io_dir(self) -> Path:
        """Per-scenario deterministic Mock IO directory (`DRAKI_MOCK_IO_DIR`)."""
        path = self.root / MOCK_IO_DIR / self.slug
        path.mkdir(parents=True, exist_ok=True)
        return path

    def mock_io_seed_path(self) -> Path:
        return self.mock_io_dir() / MOCK_IO_SEED_FILE

    def mock_io_journal_path(self) -> Path:
        return self.mock_io_dir() / MOCK_IO_JOURNAL_FILE

    def drop_previous(self) -> None:
        for base, ext in (
            (VIDEOS_DIR, ".mp4"),
            (VIDEOS_DIR, ".webm"),
            (TRACES_DIR, ".draki-trace.json"),
        ):
            for sub in (SUCCESS_SUBDIR, FAILED_SUBDIR):
                candidate = self.root / base / sub / f"{self.slug}{ext}"
                if candidate.exists():
                    candidate.unlink()

    def record_result(self, record: ScenarioRecord) -> None:
        manifest_path = self.root / MANIFEST_FILE
        entries: dict[str, dict] = {}
        if manifest_path.exists():
            try:
                loaded = json.loads(manifest_path.read_text(encoding="utf-8"))
                if isinstance(loaded, dict):
                    entries = loaded
            except Exception:
                entries = {}
        key = f"{record.feature}::{record.scenario}::{record.engine}"
        entries[key] = asdict(record)
        manifest_path.parent.mkdir(parents=True, exist_ok=True)
        tmp_path = manifest_path.with_name(f".{manifest_path.name}.{os.getpid()}.tmp")
        try:
            tmp_path.write_text(json.dumps(entries, indent=2, sort_keys=True), encoding="utf-8")
            os.replace(tmp_path, manifest_path)
        finally:
            tmp_path.unlink(missing_ok=True)


def generate_review_html(artifacts_root: Path) -> Path:
    """Build a self-contained side-by-side Iced × GPUI HTML5 video review dashboard."""
    manifest_path = artifacts_root / MANIFEST_FILE
    entries: dict[str, dict] = {}
    if manifest_path.exists():
        entries = json.loads(manifest_path.read_text(encoding="utf-8"))

    grouped: dict[tuple[str, str], dict[str, dict]] = {}
    for item in entries.values():
        key = (item["feature"], item["scenario"])
        grouped.setdefault(key, {})[item["engine"]] = item

    total = len(entries)
    passed = sum(1 for item in entries.values() if item.get("passed"))
    failed = total - passed

    cards_html: list[str] = []
    for (feature, scenario), engines in sorted(grouped.items()):
        cols: list[str] = []
        for eng in ENGINES:
            rec = engines.get(eng)
            if rec is None:
                cols.append(
                    f'<div class="engine-col empty"><div class="eng-hdr">{eng.upper()}</div>'
                    '<p class="muted">Not run yet</p></div>'
                )
                continue
            badge = '<span class="badge pass">PASS</span>' if rec["passed"] else '<span class="badge fail">FAIL</span>'
            media = (
                f'<video controls preload="metadata" playsinline src="{html.escape(rec["video_rel"])}"></video>'
                if rec.get("video_rel")
                else '<div class="no-video">No video captured</div>'
            )
            links: list[str] = []
            if rec.get("trace_rel"):
                links.append(f'<a href="{html.escape(rec["trace_rel"])}" target="_blank">Trace JSON</a>')
            if rec.get("screenshot_rel"):
                links.append(f'<a href="{html.escape(rec["screenshot_rel"])}" target="_blank">Failure PNG</a>')
            if rec.get("log_rel"):
                links.append(f'<a href="{html.escape(rec["log_rel"])}" target="_blank">App Log</a>')
            meta = (
                f'{rec.get("duration_s", 0):.1f}s · {rec.get("frame_count", 0)} frames · '
                f'{rec.get("click_count", 0)} clicks · {rec.get("event_count", 0)} events'
            )
            err_block = (
                f'<pre class="err">{html.escape(rec["error"])}</pre>'
                if rec.get("error")
                else ""
            )
            cols.append(
                f'<div class="engine-col">'
                f'<div class="eng-hdr"><strong>{eng.upper()}</strong> {badge}</div>'
                f'{media}'
                f'<div class="meta">{meta}</div>'
                f'<div class="links">{" · ".join(links)}</div>'
                f'{err_block}'
                f'</div>'
            )

        cards_html.append(
            f'<section class="card">'
            f'<div class="card-hdr"><span class="feat">{html.escape(feature)}</span>'
            f'<h2>{html.escape(scenario)}</h2></div>'
            f'<div class="grid">{"".join(cols)}</div>'
            f'</section>'
        )

    doc = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<title>Draki BDD Video Review — Iced × GPUI</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
          background: #0b0f17; color: #e2e8f0; padding: 24px 32px; }}
  header {{ display: flex; justify-content: space-between; align-items: baseline;
            border-bottom: 1px solid #1e293b; padding-bottom: 16px; margin-bottom: 24px; }}
  h1 {{ margin: 0; font-size: 22px; }}
  .summary {{ font-size: 14px; color: #94a3b8; }}
  .summary strong.ok {{ color: #34d399; }}
  .summary strong.bad {{ color: #f87171; }}
  .card {{ background: #111827; border: 1px solid #1f2937; border-radius: 14px;
           padding: 18px; margin-bottom: 20px; }}
  .card-hdr {{ margin-bottom: 14px; }}
  .feat {{ font-size: 12px; color: #38bdf8; font-family: ui-monospace, monospace; }}
  h2 {{ margin: 4px 0 0; font-size: 17px; font-weight: 600; }}
  .grid {{ display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; }}
  @media (max-width: 1080px) {{ .grid {{ grid-template-columns: 1fr; }} }}
  .engine-col {{ background: #0f172a; border: 1px solid #1e293b; border-radius: 10px; padding: 12px; }}
  .engine-col.empty {{ opacity: 0.55; }}
  .eng-hdr {{ display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }}
  .badge {{ font-size: 11px; font-weight: 700; padding: 2px 8px; border-radius: 999px; }}
  .badge.pass {{ background: rgba(16, 185, 129, 0.2); color: #34d399; }}
  .badge.fail {{ background: rgba(239, 68, 68, 0.2); color: #f87171; }}
  video {{ width: 100%; border-radius: 8px; background: #000; border: 1px solid #334155; }}
  .no-video {{ height: 180px; display: flex; align-items: center; justify-content: center;
               background: #020617; border-radius: 8px; color: #64748b; font-size: 13px; }}
  .meta {{ font-size: 12px; color: #94a3b8; margin-top: 8px; font-family: ui-monospace, monospace; }}
  .links {{ font-size: 12px; margin-top: 6px; }}
  .links a {{ color: #38bdf8; text-decoration: none; }}
  .links a:hover {{ text-decoration: underline; }}
  .err {{ margin: 8px 0 0; padding: 8px; background: #1f1115; border: 1px solid #7f1d1d;
          border-radius: 6px; color: #fca5a5; font-size: 11px; white-space: pre-wrap; max-height: 180px; overflow: auto; }}
  .muted {{ color: #64748b; font-size: 13px; }}
</style>
</head>
<body>
<header>
  <h1>Draki BDD Video Review (Iced × GPUI)</h1>
  <div class="summary">Total runs: <strong>{total}</strong> · <strong class="ok">{passed} passed</strong> · <strong class="bad">{failed} failed</strong></div>
</header>
{"".join(cards_html) or '<p class="muted">No scenario recordings yet.</p>'}
</body>
</html>
"""
    out = artifacts_root / REVIEW_HTML
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(doc, encoding="utf-8")
    return out
