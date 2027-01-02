"""Unified DevTools-driven multi-window application driver for Iced and GPUI."""

from __future__ import annotations

import shutil
import time
import uuid
from pathlib import Path
from typing import Any

from .. import config
from ..devtools_client import LiveWindowInfo, LiveWindowsResponse
from ..platform_backend import PlatformBackend
from .base import RecordingMetrics
from .native import NativeAppDriver

_MIN_PRE_EXIT_FRAMES = 2


class MultiWindowAppDriver(NativeAppDriver):
    """Drives `multi-window-iced` or `multi-window-gpui` via the unified DevTools protocol.

    Unlike the legacy X11-only harness with hardcoded pixel coordinates, every interaction
    and assertion flows through `draki-devtools` JSON-RPC 2.0 over IPC (`StateApi.windows`,
    `StateApi.nodes`, `StateApi.screenshot`, `ControlApi.click_node`, `focus_window`,
    `close_window`), so scenarios run identically across macOS, Linux, and Windows on both
    Iced and GPUI.

    Recording is on by default. Scenarios whose `close_window` terminates the process
    (`ExitOnPrimaryClose`, `ExitWhenAllClosed`) can no longer be exported over IPC afterwards,
    so the driver (a) asks DevTools to auto-save an MP4 on clean exit via
    `DRAKI_DEVTOOLS_RECORD_OUT` and (b) stages a pre-exit MP4 + trace backup before sending a
    potentially fatal `close_window`. `export_recording` promotes whichever exists.
    """

    def __init__(
        self,
        *,
        engine: str,
        binary_path: Path | None = None,
        log_path: Path | None = None,
        fps: int = config.RECORD_FPS,
        platform_backend: PlatformBackend | None = None,
        record: bool = True,
        mock_io: bool = False,
        mock_io_seed: dict[str, Any] | None = None,
        mock_io_dir: Path | None = None,
    ) -> None:
        super().__init__(
            engine=engine,
            binary_path=binary_path or config.default_multi_window_binary_path(engine),
            log_path=log_path,
            fps=fps,
            platform_backend=platform_backend,
            record=record,
            mock_io=mock_io,
            mock_io_seed=mock_io_seed,
            mock_io_dir=mock_io_dir,
        )
        self.policy: str = "primary"
        self._staging_dir: Path | None = None

    def _ensure_staging_dir(self) -> Path:
        if self._staging_dir is None:
            root = config.ensure_private_artifacts_dir(config.ARTIFACTS_DIR)
            self._staging_dir = config.ensure_private_artifacts_dir(
                root / ".pre-exit" / f"{self.engine}-{uuid.uuid4().hex[:10]}"
            )
        return self._staging_dir

    def launch_multi_window(
        self,
        *,
        policy: str = "primary",
        initial: str = "",
        timeout: float = config.UI_TIMEOUT,
        record: bool | None = None,
    ) -> None:
        self.policy = policy.strip().lower()
        extra_env: dict[str, str] = {"DRAKI_MULTI_WINDOW_POLICY": policy}
        if initial:
            extra_env["DRAKI_MULTI_WINDOW_INITIAL"] = initial
        enable_record = self.record if record is None else record
        super().launch(
            title_hint="Draki MultiWindow",
            timeout=timeout,
            extra_env=extra_env,
            record=record,
            record_out_path=(self._ensure_staging_dir() / "auto-exit.mp4") if enable_record else None,
        )
        self.wait_for_window("main", require_frame=True, timeout=timeout)

    def wait_for_window(
        self,
        label: str,
        *,
        require_frame: bool = True,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowInfo:
        """Wait for `label` to exist (and commit >= 1 frame), nudging focus if backgrounded at frame_seq=0."""
        if not require_frame:
            return super().wait_for_window(label, require_frame=False, timeout=timeout)
        deadline = time.monotonic() + timeout
        nudge_interval = min(1.0, max(0.25, timeout * 0.2))
        next_nudge = time.monotonic() + min(0.6, max(0.05, timeout * 0.25))
        last: LiveWindowsResponse | None = None
        while time.monotonic() < deadline:
            last = self.windows()
            win = last.get(label)
            if win is not None and win.frame_seq >= 1:
                return win
            now = time.monotonic()
            if win is not None and now >= next_nudge:
                next_nudge = now + nudge_interval
                try:
                    super().focus_window(label, await_frame=False)
                except Exception:
                    pass
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected window {label!r} (require_frame={require_frame}) within {timeout:.1f}s, "
            f"got {last!r}"
        )

    def focus_window(self, label: str, *, await_frame: bool = True) -> dict[str, Any]:
        """Focus `label` via DevTools and confirm focus settles against async WM FocusIn races."""
        res = super().focus_window(label, await_frame=await_frame)
        if not await_frame:
            return res
        deadline = time.monotonic() + min(3.0, config.UI_TIMEOUT)
        stable_hits = 0
        next_retry = time.monotonic() + 0.16
        while time.monotonic() < deadline:
            if self.windows().focused_window == label:
                stable_hits += 1
                if stable_hits >= 2:
                    return res
            else:
                stable_hits = 0
                now = time.monotonic()
                if now >= next_retry:
                    res = super().focus_window(label, await_frame=False)
                    next_retry = now + 0.25
            time.sleep(0.06)
        return res

    # ---- Pre-exit recording backup ----

    def _close_may_exit(self, label: str) -> bool:
        """Whether closing `label` can terminate the process under the active close policy."""
        if self.policy == "keep-alive":
            return False
        if self.policy in ("all-closed", "exit-when-all-closed"):
            try:
                labels = self.windows().labels
            except Exception:
                return True
            return label in labels and len(labels) <= 1
        return label == "main"

    def _recorded_frames(self) -> int:
        assert self.client is not None
        return int(self.client.snapshot().get("recorder", {}).get("frame_count", 0))

    def stage_pre_exit_recording(self, *, timeout: float = 3.0) -> bool:
        """Wait for >= 2 recorded frames, then export backup MP4 + trace into the staging dir."""
        if not self.recording_enabled or self.client is None or not self.is_running:
            return False
        staging = self._ensure_staging_dir()
        video = staging / "pre-exit.mp4"
        trace = staging / "pre-exit.draki-trace.json"
        try:
            deadline = time.monotonic() + timeout
            frames = self._recorded_frames()
            while frames < _MIN_PRE_EXIT_FRAMES and time.monotonic() < deadline:
                time.sleep(0.08)
                frames = self._recorded_frames()
            if frames <= 0:
                return False
            rec = self.client.snapshot().get("recorder", {})
            metrics = RecordingMetrics(
                frame_count=int(rec.get("frame_count", frames)),
                click_count=int(rec.get("click_count", 0)),
                event_count=int(rec.get("event_count", 0)),
                duration_ms=int(rec.get("duration_ms", 0)),
            )
            staged = False
            try:
                self.client.export_recording(fmt="trace", path=trace, draw_cursor=True)
                if trace.exists() and trace.stat().st_size > 0:
                    self._pre_exit_trace = trace
            except Exception as err:
                print(f"[draki-bdd] pre-exit trace export warning ({self.engine}): {err}")
            try:
                self.client.export_recording(fmt="mp4", path=video, draw_cursor=True)
                if video.exists() and video.stat().st_size > 0:
                    self._pre_exit_video = video
                    staged = True
            except Exception as err:
                print(f"[draki-bdd] pre-exit mp4 export warning ({self.engine}): {err}")
            if staged or self._pre_exit_trace is not None:
                self._pre_exit_metrics = metrics
            return staged
        except Exception as err:
            print(f"[draki-bdd] pre-exit recording stage skipped ({self.engine}): {err}")
            return False

    def close_window(self, label: str, *, await_frame: bool = False) -> dict[str, Any]:
        if self._close_may_exit(label):
            self.stage_pre_exit_recording()
        return super().close_window(label, await_frame=await_frame)

    def export_recording(self, *, video_path: Path, trace_path: Path) -> RecordingMetrics:
        if self.is_running or self._proc is None:
            return super().export_recording(video_path=video_path, trace_path=trace_path)
        return self._promote_exited_recording(video_path=video_path, trace_path=trace_path)

    def _promote_exited_recording(self, *, video_path: Path, trace_path: Path) -> RecordingMetrics:
        """Promote the auto-saved or pre-exit MP4/trace after the process already exited."""
        metrics = RecordingMetrics()
        staged_metrics = self._pre_exit_metrics
        auto = self.record_out_path
        auto_ok = auto is not None and auto.is_file() and auto.stat().st_size > 0
        pre_ok = (
            self._pre_exit_video is not None
            and self._pre_exit_video.is_file()
            and self._pre_exit_video.stat().st_size > 0
        )
        # A clean exit finalized the auto-export (includes the exit moment); otherwise prefer the backup.
        clean_exit = self._proc is not None and self._proc.returncode == 0
        candidates: list[Path] = []
        if auto_ok and (clean_exit or not pre_ok):
            candidates.append(auto)  # type: ignore[arg-type]
        if pre_ok:
            candidates.append(self._pre_exit_video)  # type: ignore[arg-type]
        if auto_ok and auto not in candidates:
            candidates.append(auto)  # type: ignore[arg-type]
        for src in candidates:
            try:
                video_path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(src, video_path)
            except OSError as err:
                print(f"[draki-bdd] video promotion warning ({self.engine}): {err}")
                continue
            if video_path.exists() and video_path.stat().st_size > 0:
                metrics.video_path = video_path
                break

        trace = self._pre_exit_trace
        if trace is not None and trace.is_file() and trace.stat().st_size > 0:
            try:
                trace_path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(trace, trace_path)
                metrics.trace_path = trace_path
            except OSError as err:
                print(f"[draki-bdd] trace promotion warning ({self.engine}): {err}")

        if staged_metrics is not None:
            metrics.frame_count = staged_metrics.frame_count
            metrics.click_count = staged_metrics.click_count
            metrics.event_count = staged_metrics.event_count
            metrics.duration_ms = staged_metrics.duration_ms
        if metrics.video_path is not None and metrics.frame_count <= 0:
            # Auto-saved MP4 without a staged snapshot still proves >= 1 captured frame.
            metrics.frame_count = 1
        return metrics

    def stop(self) -> None:
        super().stop()
        if self._staging_dir is not None:
            shutil.rmtree(self._staging_dir, ignore_errors=True)
            self._staging_dir = None
