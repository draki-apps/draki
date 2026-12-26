"""Behave lifecycle hooks for the multi-window X11 BDD test suite."""

from __future__ import annotations

import atexit
import os
import shutil
import signal
import sys
import tempfile
from pathlib import Path

SUITE_ROOT = Path(__file__).resolve().parents[1]
if str(SUITE_ROOT) not in sys.path:
    sys.path.insert(0, str(SUITE_ROOT))

from driver import MultiWindowDriver, cleanup_active_drivers  # noqa: E402


def _force_cleanup(*_args) -> None:
    cleanup_active_drivers()


def before_all(context) -> None:
    atexit.register(_force_cleanup)
    for sig in (signal.SIGTERM, signal.SIGINT):
        try:
            previous = signal.getsignal(sig)

            def _handler(signum, frame, _prev=previous):
                cleanup_active_drivers()
                if callable(_prev):
                    _prev(signum, frame)
                raise SystemExit(128 + signum)

            signal.signal(sig, _handler)
        except Exception:
            pass
    context.engine = os.environ.get("DRAKI_BDD_ENGINE", "iced")
    custom_artifacts = os.environ.get("DRAKI_MW_BDD_ARTIFACTS")
    if custom_artifacts:
        context.artifacts_dir = Path(custom_artifacts)
        context.artifacts_dir.mkdir(parents=True, exist_ok=True)
        context._owns_artifacts_dir = False
    else:
        context.artifacts_dir = Path(tempfile.mkdtemp(prefix="draki-mw-bdd-"))
        context._owns_artifacts_dir = True


def before_scenario(context, scenario) -> None:
    slug = "".join(ch if ch.isalnum() else "_" for ch in scenario.name)[:80]
    log_path = context.artifacts_dir / f"{slug}__{context.engine}.log"
    context.driver = MultiWindowDriver(engine=context.engine, log_path=log_path)


def after_scenario(context, scenario) -> None:
    driver: MultiWindowDriver | None = getattr(context, "driver", None)
    if driver is None:
        return
    if scenario.status != "passed":
        logs = driver.read_logs()
        if logs.strip():
            tail = "\n".join(logs.splitlines()[-40:])
            print(f"[draki-mw-bdd] Log tail ({context.engine}):\n{tail}")
    driver.stop()
    if scenario.status == "passed" and driver.log_path is not None:
        driver.log_path.unlink(missing_ok=True)


def after_all(context) -> None:
    cleanup_active_drivers()
    if getattr(context, "_owns_artifacts_dir", False):
        artifacts_dir: Path | None = getattr(context, "artifacts_dir", None)
        if artifacts_dir is not None and artifacts_dir.exists():
            if not any(artifacts_dir.iterdir()):
                shutil.rmtree(artifacts_dir, ignore_errors=True)
