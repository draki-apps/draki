"""Behave environment hooks: isolated Draki app launch, recording, archiving, and cleanup."""

from __future__ import annotations

import atexit
import os
import signal
import sys
import time
from pathlib import Path

BDD_ROOT = Path(__file__).resolve().parents[1]
SRC = BDD_ROOT / "src"
if str(SRC) not in sys.path:
    sys.path.insert(0, str(SRC))

from draki_bdd import config  # noqa: E402
from draki_bdd.artifacts import (  # noqa: E402
    ScenarioArtifacts,
    ScenarioRecord,
    generate_review_html,
)
from draki_bdd.drivers import (  # noqa: E402
    BaseAppDriver,
    DevToolsScreen,
    MultiWindowAppDriver,
    MultiWindowScreen,
    NativeAppDriver,
    WebAppDriver,
    cleanup_registered_drivers,
    cleanup_registered_web_drivers,
)
from draki_bdd.status_tracker import update_status_file  # noqa: E402


def _force_cleanup(*_args) -> None:
    cleanup_registered_drivers()
    cleanup_registered_web_drivers()


def before_all(context) -> None:
    atexit.register(_force_cleanup)
    for sig in (signal.SIGTERM, signal.SIGINT):
        try:
            previous = signal.getsignal(sig)

            def _handler(signum, frame, _prev=previous):
                _force_cleanup()
                if callable(_prev):
                    _prev(signum, frame)
                raise SystemExit(128 + signum)

            signal.signal(sig, _handler)
        except Exception:
            pass

    context.engine = config.ENGINE
    context.artifacts_root = config.ARTIFACTS_DIR
    config.ensure_private_artifacts_dir(context.artifacts_root)
    context.executed: dict[tuple[str, str], bool] = {}


def before_scenario(context, scenario) -> None:
    feature_rel = _feature_rel_path(scenario.feature.filename)
    tags = set(scenario.tags) | set(scenario.feature.tags)
    context.feature_rel = feature_rel
    context.scenario_started_at = time.monotonic()
    context.scenario_artifacts = ScenarioArtifacts(
        context.artifacts_root,
        feature=feature_rel,
        scenario=scenario.name,
        engine=context.engine,
    )
    if "multi-window" in tags:
        mw_driver = MultiWindowAppDriver(
            engine=context.engine,
            log_path=context.scenario_artifacts.log_path(),
        )
        context.app = mw_driver
        context.mw_screen = MultiWindowScreen(mw_driver)
        context.devtools_screen = DevToolsScreen(mw_driver)
    elif context.engine == "web":
        web_driver = WebAppDriver(
            dist_dir=config.default_web_dist_dir(),
            log_path=context.scenario_artifacts.log_path(),
        )
        context.app = web_driver
        context.mw_screen = None
        context.devtools_screen = DevToolsScreen(web_driver)
    else:
        native_driver = NativeAppDriver(
            engine=context.engine,
            log_path=context.scenario_artifacts.log_path(),
        )
        context.app = native_driver
        context.mw_screen = None
        context.devtools_screen = DevToolsScreen(native_driver)

    context.last_snapshot = None
    context.measured_width = None
    context.measured_y = None


def after_scenario(context, scenario) -> None:
    passed = scenario.status == "passed"
    duration_s = time.monotonic() - getattr(context, "scenario_started_at", time.monotonic())
    artifacts: ScenarioArtifacts = context.scenario_artifacts
    app: BaseAppDriver | None = getattr(context, "app", None)

    artifacts.drop_previous()
    video_path = artifacts.video_path(passed=passed)
    trace_path = artifacts.trace_path(passed=passed)
    screenshot_path: Path | None = None
    error_msg: str | None = None

    metrics_frames = 0
    metrics_clicks = 0
    metrics_events = 0
    saved_video: Path | None = None
    saved_trace: Path | None = None

    if app is not None:
        try:
            if not passed:
                screenshot_path = app.save_screenshot(artifacts.screenshot_path())
                if screenshot_path is not None:
                    print(f"[draki-bdd] Failure screenshot saved to {screenshot_path}")
            try:
                metrics = app.export_recording(video_path=video_path, trace_path=trace_path)
                metrics_frames = metrics.frame_count
                metrics_clicks = metrics.click_count
                metrics_events = metrics.event_count
                saved_video = metrics.video_path
                saved_trace = metrics.trace_path
                if saved_video is not None:
                    print(
                        f"[draki-bdd] Video saved to {saved_video} "
                        f"({metrics_frames}f, {metrics_clicks} clicks, {metrics_events} events)"
                    )
                elif passed and metrics_frames > 0:
                    raise RuntimeError(
                        f"Recording captured {metrics_frames} frames but MP4 export produced no file"
                    )
            except Exception as err:
                print(f"[draki-bdd] Recording export failed: {err}")
                if passed:
                    passed = False
                    error_msg = f"Recording export failed: {err}"

            if not passed:
                logs = app.read_logs()
                if logs.strip():
                    tail = "\n".join(logs.splitlines()[-50:])
                    print(f"[draki-bdd] App log tail ({context.engine}):\n{tail}")
                if error_msg is None:
                    error_msg = _extract_scenario_error(scenario)
        finally:
            app.stop()

    log_path = artifacts.log_path()
    record = ScenarioRecord(
        feature=context.feature_rel,
        scenario=scenario.name,
        engine=context.engine,
        passed=passed,
        duration_s=duration_s,
        frame_count=metrics_frames,
        click_count=metrics_clicks,
        event_count=metrics_events,
        video_rel=_rel_or_none(saved_video, context.artifacts_root),
        trace_rel=_rel_or_none(saved_trace, context.artifacts_root),
        screenshot_rel=_rel_or_none(screenshot_path, context.artifacts_root),
        log_rel=_rel_or_none(log_path if log_path.exists() else None, context.artifacts_root),
        error=error_msg,
    )
    artifacts.record_result(record)
    context.executed[(context.feature_rel, scenario.name)] = passed


def after_all(context) -> None:
    _force_cleanup()
    review = generate_review_html(context.artifacts_root)
    print(f"[draki-bdd] Video review dashboard written to {review}")
    executed: dict[tuple[str, str], bool] = getattr(context, "executed", {})
    is_ci = os.environ.get("CI", "").strip().lower() in ("1", "true", "yes")
    if executed and not is_ci:
        total = len(executed)
        passed = sum(1 for ok in executed.values() if ok)
        note = f"{context.engine} run ({passed}/{total} passed)"
        status_file = update_status_file(
            engine=context.engine,
            executed=executed,
            summary_note=note,
        )
        print(f"[draki-bdd] Status tracker updated: {status_file}")


def _feature_rel_path(filename: str) -> str:
    p = Path(filename)
    try:
        return p.resolve().relative_to(BDD_ROOT.resolve()).as_posix()
    except Exception:
        return f"features/{p.name}"


def _rel_or_none(path: Path | None, root: Path) -> str | None:
    if path is None or not path.exists():
        return None
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except Exception:
        return str(path)


def _extract_scenario_error(scenario) -> str | None:
    for step in scenario.steps:
        if step.status == "failed" and step.error_message:
            return f"{step.keyword} {step.name}\n{step.error_message}"
    return None
