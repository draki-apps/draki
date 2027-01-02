"""Object-oriented native application driver for Iced and GPUI Draki apps."""

from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import uuid
from collections.abc import Callable
from pathlib import Path
from typing import Any

from .. import config
from ..devtools_client import DevToolsClient, LiveNode, LiveNodesResponse
from ..platform_backend import PlatformBackend, WindowGeometry, create_platform_backend
from .base import BaseAppDriver, RecordingMetrics

_ACTIVE_DRIVERS: list[NativeAppDriver] = []


def cleanup_registered_drivers() -> None:
    """Terminate any lingering Draki app processes on teardown or signal."""
    for driver in list(_ACTIVE_DRIVERS):
        try:
            driver.stop()
        except Exception:
            pass
    _ACTIVE_DRIVERS.clear()


def _allocate_ipc_endpoint(engine: str) -> str:
    token = f"draki-bdd-{engine}-{os.getpid()}-{uuid.uuid4().hex[:8]}"
    if sys.platform == "win32":
        return f"ipc://{token}"
    dir_name = f"draki-bdd-ipc-{os.getuid()}"
    base_dir = Path(os.environ.get("XDG_RUNTIME_DIR") or tempfile.gettempdir())
    candidate = base_dir / dir_name
    # Keep Unix domain socket paths well under macOS SUN_LEN (104 bytes) even after `/private` resolution.
    if len(str(candidate)) > 56:
        candidate = Path("/tmp") / dir_name
    sock_dir = config.ensure_private_artifacts_dir(candidate)
    return f"ipc://{sock_dir / f'{token}.sock'}"


class NativeAppDriver(BaseAppDriver):
    """Drives a compiled native Draki application (Iced / GPUI) via DevTools + OS backend."""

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
        self.engine = engine
        self.binary_path = binary_path or config.default_binary_path(engine)
        self.log_path = log_path
        self.fps = fps
        self.record = record
        self.platform: PlatformBackend = platform_backend or create_platform_backend()
        # Preserve legacy `.x11` attribute alias for callers/tests.
        self.x11: PlatformBackend = self.platform
        self.endpoint: str = ""
        self.client: DevToolsClient | None = None
        self.window: WindowGeometry | None = None
        self._title_hint: str | None = None
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_file: Any = None
        # Auto-export target (`DRAKI_DEVTOOLS_RECORD_OUT`) written by DevToolsSession::drop.
        self.record_out_path: Path | None = None
        self.recording_enabled: bool = record
        # Pre-exit backup recording staged before a `close_window` that may end the process.
        self._pre_exit_video: Path | None = None
        self._pre_exit_trace: Path | None = None
        self._pre_exit_metrics: RecordingMetrics | None = None
        # Deterministic Mock IO harness wiring (`DRAKI_MOCK_IO*`).
        self.mock_io = mock_io
        self.mock_io_seed = mock_io_seed
        self._mock_io_dir = mock_io_dir

    @property
    def mock_io_dir(self) -> Path:
        if self._mock_io_dir is None:
            token = f"{self.engine}-{os.getpid()}-{uuid.uuid4().hex[:8]}"
            self._mock_io_dir = config.ARTIFACTS_DIR / "mock-io" / token
        return self._mock_io_dir

    @property
    def mock_io_seed_path(self) -> Path:
        return self.mock_io_dir / "seed.json"

    @property
    def mock_io_journal_path(self) -> Path:
        return self.mock_io_dir / "journal.jsonl"

    @property
    def is_running(self) -> bool:
        return self._proc is not None and self._proc.poll() is None

    @property
    def devtools(self) -> DevToolsClient:
        if self.client is None:
            raise RuntimeError("NativeAppDriver has no active DevToolsClient; call launch() first.")
        return self.client

    def launch(
        self,
        *,
        title_hint: str = "Draki",
        timeout: float = config.UI_TIMEOUT,
        extra_env: dict[str, str] | None = None,
        record: bool | None = None,
        record_out_path: Path | None = None,
        mock_io: bool | None = None,
        mock_io_seed: dict[str, Any] | None = None,
    ) -> None:
        if not self.binary_path.is_file():
            raise FileNotFoundError(
                f"Draki {self.engine} binary not found at {self.binary_path}. "
                "Compile the binary before running BDD scenarios."
            )

        enable_record = self.record if record is None else record
        self.recording_enabled = enable_record
        self.platform.clear_notifications()
        self._title_hint = title_hint
        self.endpoint = _allocate_ipc_endpoint(self.engine)
        export_dir = config.ensure_private_artifacts_dir(config.ARTIFACTS_DIR)
        env = dict(os.environ)
        env["DRAKI_DEVTOOLS"] = "1"
        env["DRAKI_DEVTOOLS_CONTROL"] = "1"
        env["DRAKI_DEVTOOLS_ENDPOINT"] = self.endpoint
        env["DRAKI_DEVTOOLS_EXPORT_DIR"] = str(export_dir)
        if not env.get("DRAKI_CODEMAP", "").strip():
            default_codemap = config.resolve_default_codemap_path(self.engine, self.binary_path)
            if default_codemap is not None:
                env["DRAKI_CODEMAP"] = str(default_codemap)
        if enable_record:
            env["DRAKI_DEVTOOLS_RECORD"] = "1"
            env["DRAKI_DEVTOOLS_RECORD_FPS"] = str(self.fps)
            env["DRAKI_DEVTOOLS_OVERLAY"] = "1"
        else:
            env.pop("DRAKI_DEVTOOLS_RECORD", None)
            env.pop("DRAKI_DEVTOOLS_OVERLAY", None)
        env.pop("DRAKI_DEVTOOLS_RECORD_OUT", None)
        self.record_out_path = None
        if enable_record and record_out_path is not None:
            record_out_path.parent.mkdir(parents=True, exist_ok=True)
            record_out_path.unlink(missing_ok=True)
            self.record_out_path = record_out_path
            env["DRAKI_DEVTOOLS_RECORD_OUT"] = str(record_out_path)
        self._pre_exit_video = None
        self._pre_exit_trace = None
        self._pre_exit_metrics = None
        self._apply_mock_io_env(env, mock_io=mock_io, mock_io_seed=mock_io_seed)
        if self.platform.uses_notification_log_env:
            env["DRAKI_NOTIFICATION_LOG"] = str(config.NOTIFICATIONS_LOG)
        if self.engine == "iced" and "ICED_BACKEND" not in env:
            env["ICED_BACKEND"] = config.ICED_BACKEND
        if extra_env:
            env.update(extra_env)

        if self.log_path is not None:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self._log_file = self.log_path.open("wb")
            out_target = self._log_file
        else:
            out_target = subprocess.DEVNULL

        popen_kwargs: dict[str, Any] = {
            "env": env,
            "stdout": out_target,
            "stderr": subprocess.STDOUT,
        }
        if sys.platform == "win32":
            popen_kwargs["creationflags"] = getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
        else:
            popen_kwargs["start_new_session"] = True

        self._proc = subprocess.Popen([str(self.binary_path)], **popen_kwargs)
        _ACTIVE_DRIVERS.append(self)
        self.client = DevToolsClient(self.endpoint)

        # 1. Prove DevTools JSON-RPC IPC readiness via health probe.
        self._wait_for_health(timeout=timeout)
        # 2. Prove the native window is mapped and ready on the host OS.
        self.window = self.platform.wait_for_window(
            pid=self._proc.pid,
            title_hint=title_hint,
            timeout=timeout,
            client=self.client,
        )
        # 3. Prove the app rendered at least one full frame with live node bounds.
        self._wait_for_first_frame(timeout=timeout)
        # 4. Wait for initial entrance/Collapsible animations to settle so clicks never hit moving bounds.
        self.wait_until_layout_stable(
            timeout=max(4.0, min(timeout, 8.0)),
            require_frame_advance=(self.engine == "iced"),
        )

    def _apply_mock_io_env(
        self,
        env: dict[str, str],
        *,
        mock_io: bool | None,
        mock_io_seed: dict[str, Any] | None,
    ) -> None:
        """Wire `DRAKI_MOCK_IO*` env vars (and clear inherited ones when disabled)."""
        for key in (
            "DRAKI_MOCK_IO",
            "DRAKI_MOCK_IO_JOURNAL",
            "DRAKI_MOCK_IO_DIR",
            "DRAKI_MOCK_IO_SEED",
        ):
            env.pop(key, None)
        if mock_io_seed is not None:
            self.mock_io_seed = mock_io_seed
        enabled = self.mock_io if mock_io is None else mock_io
        if not enabled:
            return
        self.mock_io = True
        mock_dir = self.mock_io_dir
        mock_dir.mkdir(parents=True, exist_ok=True)
        self.mock_io_journal_path.unlink(missing_ok=True)
        env["DRAKI_MOCK_IO"] = "1"
        env["DRAKI_MOCK_IO_JOURNAL"] = str(self.mock_io_journal_path)
        env["DRAKI_MOCK_IO_DIR"] = str(mock_dir)
        if self.mock_io_seed is not None:
            self.mock_io_seed_path.write_text(
                json.dumps(self.mock_io_seed, indent=2, sort_keys=True), encoding="utf-8"
            )
            env["DRAKI_MOCK_IO_SEED"] = str(self.mock_io_seed_path)

    def mock_io_journal(self) -> list[dict[str, Any]]:
        """Parse the Mock IO JSONL journal, ignoring missing files and partial/invalid lines."""
        try:
            raw = self.mock_io_journal_path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            return []
        entries: list[dict[str, Any]] = []
        for line in raw.splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                item = json.loads(line)
            except ValueError:
                continue
            if isinstance(item, dict):
                entries.append(item)
        return entries

    def wait_for_mock_io(
        self,
        plugin: str,
        op: str,
        *,
        match: Callable[[dict[str, Any]], bool] | None = None,
        timeout: float = 5.0,
    ) -> dict[str, Any]:
        """Wait for a journal entry with `plugin`/`op` (and optional `match` predicate)."""
        expected_plugin = plugin.strip().replace("_", "-")
        deadline = time.monotonic() + timeout
        seen: list[dict[str, Any]] = []
        while True:
            seen = self.mock_io_journal()
            for entry in seen:
                entry_plugin = str(entry.get("plugin") or "").strip().replace("_", "-")
                if entry_plugin == expected_plugin and entry.get("op") == op:
                    if match is None or match(entry):
                        return entry
            if time.monotonic() >= deadline:
                break
            time.sleep(0.05)
        summary = [(e.get("plugin"), e.get("op")) for e in seen]
        raise AssertionError(
            f"Expected Mock IO journal entry {plugin}.{op} within {timeout:.1f}s, journal: {summary!r}"
        )

    def _ensure_alive(self) -> None:
        if self._proc is not None and self._proc.poll() is not None:
            code = self._proc.returncode
            tail = self.read_logs()[-2000:]
            raise AssertionError(
                f"Draki {self.engine} app exited prematurely with code {code}.\nLog tail:\n{tail}"
            )

    def wait_for_exit(self, *, timeout: float = 12.0) -> int:
        assert self._proc is not None, "Process was never launched"
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            code = self._proc.poll()
            if code is not None:
                return int(code)
            time.sleep(0.08)
        raise AssertionError(
            f"Draki {self.engine} process (pid={self._proc.pid}) did not exit within {timeout:.1f}s"
        )

    def _wait_for_health(self, *, timeout: float) -> None:
        assert self.client is not None
        deadline = time.monotonic() + timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            self._ensure_alive()
            try:
                data = self.client.health()
                if data.get("ok") is True:
                    return
            except Exception as err:
                last_err = err
            time.sleep(0.1)
        raise AssertionError(
            f"DevTools JSON-RPC health endpoint did not become ready at {self.endpoint} "
            f"within {timeout:.1f}s: {last_err}"
        )

    def _wait_for_first_frame(self, *, timeout: float) -> LiveNodesResponse:
        assert self.client is not None
        deadline = time.monotonic() + timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            self._ensure_alive()
            try:
                res = self.client.nodes()
                if res.frame_seq >= 1 and res.nodes:
                    return res
            except Exception as err:
                last_err = err
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"App did not report any live tracked nodes via StateApi.nodes "
            f"within {timeout:.1f}s (last error: {last_err})"
        )

    def refresh_window(self) -> WindowGeometry:
        assert self._proc is not None
        geom = self.platform.find_window(
            pid=self._proc.pid,
            title_hint=self._title_hint,
            client=self.client,
        )
        if geom is not None:
            self.window = geom
        assert self.window is not None
        return self.window

    def wait_until_layout_stable(
        self,
        *,
        timeout: float = 2.5,
        min_wait: float = 0.45,
        interval: float = 0.08,
        tolerance_px: float = 1.0,
        raise_on_timeout: bool = True,
        require_frame_advance: bool = False,
    ) -> None:
        assert self.client is not None
        initial_seq = self.client.nodes().frame_seq
        if min_wait > 0:
            time.sleep(min_wait)
        deadline = time.monotonic() + timeout
        prev_bounds: dict[str, tuple[float, float, float, float]] | None = None
        prev_seq: int | None = None
        stable_rounds = 0
        while time.monotonic() < deadline:
            self._ensure_alive()
            res = self.client.nodes()
            cur_bounds = {
                f"{n.window_label}:{n.node_id}:{n.test_id}": (n.x, n.y, n.width, n.height)
                for n in res.nodes
                if n.test_id and n.is_visible
            }
            if require_frame_advance and res.frame_seq <= initial_seq:
                prev_bounds = cur_bounds
                prev_seq = res.frame_seq
                stable_rounds = 0
                time.sleep(interval)
                continue
            if prev_bounds is not None and cur_bounds and cur_bounds.keys() == prev_bounds.keys():
                max_delta = 0.0
                for key, rect in cur_bounds.items():
                    old = prev_bounds[key]
                    max_delta = max(
                        max_delta,
                        abs(rect[0] - old[0]),
                        abs(rect[1] - old[1]),
                        abs(rect[2] - old[2]),
                        abs(rect[3] - old[3]),
                    )
                if max_delta <= tolerance_px:
                    if not require_frame_advance or (
                        prev_seq is not None and res.frame_seq > prev_seq
                    ):
                        stable_rounds += 1
                        if stable_rounds >= 2:
                            return
                else:
                    stable_rounds = 0
            else:
                stable_rounds = 0
            prev_bounds = cur_bounds
            prev_seq = res.frame_seq
            time.sleep(interval)
        if raise_on_timeout:
            raise AssertionError(f"Layout did not stabilize within {timeout:.1f}s")

    def _wait_for_stable_node(
        self,
        test_id: str,
        *,
        nth: int = 0,
        window_label: str | None = None,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveNode:
        node = self.wait_for_node(test_id, nth=nth, window_label=window_label, timeout=timeout)
        settle_deadline = time.monotonic() + 1.0
        while time.monotonic() < settle_deadline:
            time.sleep(0.05)
            matching = [n for n in self.nodes(test_id, window_label=window_label) if n.is_visible]
            if len(matching) <= nth:
                node = self.wait_for_node(
                    test_id, nth=nth, window_label=window_label, timeout=timeout
                )
                continue
            latest = matching[nth]
            if (
                abs(latest.x - node.x) <= 1.5
                and abs(latest.y - node.y) <= 1.5
                and abs(latest.width - node.width) <= 1.5
                and abs(latest.height - node.height) <= 1.5
            ):
                return latest
            node = latest
        return node

    def focus_and_refresh_window(self) -> WindowGeometry:
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
        return self.refresh_window()

    _focus_and_refresh_window = focus_and_refresh_window

    def _await_post_click_frame(self, before_seq: int | None) -> None:
        if before_seq is None or self.client is None:
            time.sleep(0.15)
            return
        time.sleep(0.05)
        deadline = time.monotonic() + 0.85
        while time.monotonic() < deadline:
            try:
                if self.client.nodes().frame_seq > before_seq:
                    time.sleep(0.03)
                    return
            except Exception:
                break
            time.sleep(config.POLL_INTERVAL)

    def click(self, test_id: str, *, nth: int = 0, button: int = 1) -> LiveNode:
        node = self._wait_for_stable_node(test_id, nth=nth)
        win = self._focus_and_refresh_window()
        before_seq: int | None = None
        if self.client is not None:
            try:
                snap_nodes = self.client.nodes()
                before_seq = snap_nodes.frame_seq
                refreshed = [
                    n for n in snap_nodes.for_window(None) if n.test_id == test_id and n.is_visible
                ]
                if len(refreshed) > nth:
                    node = refreshed[nth]
            except Exception:
                pass
        cx, cy = node.center
        self.platform.click(cx, cy, button=button, win=win, client=self.client)
        self._await_post_click_frame(before_seq)
        return node

    def right_click(self, test_id: str, *, nth: int = 0) -> LiveNode:
        return self.click(test_id, nth=nth, button=3)

    def hover(self, test_id: str, *, nth: int = 0) -> LiveNode:
        node = self._wait_for_stable_node(test_id, nth=nth)
        win = self._focus_and_refresh_window()
        cx, cy = node.center
        self.platform.smooth_move(cx, cy, win=win, client=self.client)
        time.sleep(0.15)
        return node

    def fill(self, test_id: str, text: str, *, clear: bool = True, nth: int = 0) -> LiveNode:
        node = self.click(test_id, nth=nth)
        time.sleep(0.08)
        if clear:
            self.platform.press_key(self.platform.select_all_combo, client=self.client)
            time.sleep(0.05)
            self.platform.press_key("BackSpace", client=self.client)
            if node.tag in ("Input", "GpuiInput"):
                self.wait_for_text(test_id, "", contains=False, nth=nth, timeout=5.0)
        if text:
            self.platform.type_text(text, client=self.client)
            if node.tag in ("Input", "GpuiInput"):
                self.wait_for_text(test_id, text, contains=False, nth=nth, timeout=5.0)
            else:
                time.sleep(0.12)
        return node

    def press_key(self, key_combo: str) -> None:
        self._focus_and_refresh_window()
        self.platform.press_key(key_combo, client=self.client)
        time.sleep(0.12)

    def scroll_on(self, test_id: str, *, clicks: int) -> None:
        node = self._wait_for_stable_node(test_id)
        win = self._focus_and_refresh_window()
        cx, cy = node.center
        res = self.devtools.nodes()
        vw = res.viewport_width or float(win.width)
        vh = res.viewport_height or float(win.height)
        vis_left = max(node.x + 4.0, 8.0)
        vis_right = min(node.x + node.width - 4.0, vw - 8.0)
        vis_top = max(node.y + 4.0, 8.0)
        vis_bottom = min(node.y + node.height - 4.0, vh - 8.0)
        if vis_left <= vis_right:
            cx = min(max(cx, vis_left), vis_right)
        if vis_top <= vis_bottom:
            cy = min(max(cy, vis_top), vis_bottom)
        self.platform.scroll(cx, cy, clicks=clicks, win=win, client=self.client)
        time.sleep(0.15)

    def drag_slider(self, test_id: str, fraction: float) -> LiveNode:
        node = self._wait_for_stable_node(test_id)
        win = self._focus_and_refresh_window()
        clamped = max(0.05, min(0.95, fraction))
        cy = node.y + node.height / 2.0
        start_x = node.x + node.width * 0.15
        end_x = node.x + node.width * clamped
        self.platform.drag(start_x, cy, end_x, cy, win=win, client=self.client)
        time.sleep(0.15)
        return node

    def write_clipboard(self, text: str) -> None:
        self.platform.clipboard_write(text)

    def wait_for_clipboard(
        self,
        expected: str,
        *,
        contains: bool = False,
        timeout: float = 5.0,
    ) -> str:
        deadline = time.monotonic() + timeout
        last = ""
        while time.monotonic() < deadline:
            last = self.platform.clipboard_read()
            if (expected in last) if contains else (last == expected):
                return last
            time.sleep(0.1)
        mode = "contain" if contains else "equal"
        raise AssertionError(f"Expected clipboard to {mode} {expected!r}, got {last!r}")

    def wait_for_notification(self, summary: str, *, timeout: float = 5.0) -> tuple[str, str]:
        deadline = time.monotonic() + timeout
        last: list[tuple[str, str]] = []
        while time.monotonic() < deadline:
            last = self.platform.notifications()
            for item in last:
                if summary in item[0]:
                    return item
            time.sleep(0.1)
        raise AssertionError(f"Expected notification summary {summary!r}, recorded: {last!r}")

    def export_recording(
        self,
        *,
        video_path: Path,
        trace_path: Path,
    ) -> RecordingMetrics:
        metrics = RecordingMetrics()
        if self.client is None or not self.is_running:
            return metrics

        try:
            self.wait_until_layout_stable(
                timeout=3.0,
                min_wait=0.0,
                raise_on_timeout=False,
                require_frame_advance=(self.engine == "iced"),
            )
        except Exception:
            pass

        try:
            baseline_frames = int(self.client.snapshot().get("recorder", {}).get("frame_count", 0))
            target_frames = baseline_frames + 2
            deadline = time.monotonic() + 2.5
            while time.monotonic() < deadline:
                cur_frames = int(self.client.snapshot().get("recorder", {}).get("frame_count", 0))
                if cur_frames >= target_frames:
                    break
                time.sleep(0.08)
        except Exception:
            time.sleep(0.35)

        snap = self.client.command({"type": "record_stop"})
        rec = snap.get("recorder", {})
        metrics.frame_count = int(rec.get("frame_count", 0))
        metrics.click_count = int(rec.get("click_count", 0))
        metrics.event_count = int(rec.get("event_count", 0))
        metrics.duration_ms = int(rec.get("duration_ms", 0))

        trace_dir = trace_path.parent
        trace_dir.mkdir(parents=True, exist_ok=True)
        resolved_trace = trace_dir.resolve() / trace_path.name
        try:
            self.client.export_recording(fmt="trace", path=resolved_trace, draw_cursor=True)
            if resolved_trace.exists() and resolved_trace.stat().st_size > 0:
                metrics.trace_path = resolved_trace
        except Exception as err:
            print(f"[draki-bdd] trace export warning ({self.engine}): {err}")

        if metrics.frame_count > 0:
            video_dir = video_path.parent
            video_dir.mkdir(parents=True, exist_ok=True)
            resolved_video = video_dir.resolve() / video_path.name
            try:
                self.client.export_recording(fmt="mp4", path=resolved_video, draw_cursor=True)
                if resolved_video.exists() and resolved_video.stat().st_size > 0:
                    metrics.video_path = resolved_video
            except Exception as err:
                print(f"[draki-bdd] mp4 export warning ({self.engine}): {err}")
        return metrics

    def save_screenshot(self, path: Path) -> Path | None:
        if self.client is not None and self.is_running:
            try:
                png = self.client.screenshot()
                if png:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(png)
                    return path
            except Exception:
                pass
        try:
            return self.platform.screenshot(path, region=self.window, client=self.client)
        except Exception as err:
            print(f"[draki-bdd] screenshot capture failed: {err}")
            return None

    def read_logs(self) -> str:
        if self.log_path is None or not self.log_path.exists():
            return ""
        return self.log_path.read_text(encoding="utf-8", errors="replace")

    def stop(self) -> None:
        if self in _ACTIVE_DRIVERS:
            _ACTIVE_DRIVERS.remove(self)
        if self.client is not None:
            try:
                self.client.close()
            except Exception:
                pass
            self.client = None
        if self._proc is not None:
            if self._proc.poll() is None:
                if sys.platform == "win32":
                    try:
                        self._proc.terminate()
                        self._proc.wait(timeout=3.0)
                    except Exception:
                        try:
                            self._proc.kill()
                            self._proc.wait(timeout=2.0)
                        except Exception:
                            pass
                else:
                    try:
                        os.killpg(os.getpgid(self._proc.pid), signal.SIGTERM)
                        self._proc.wait(timeout=3.0)
                    except Exception:
                        try:
                            os.killpg(os.getpgid(self._proc.pid), signal.SIGKILL)
                            self._proc.wait(timeout=2.0)
                        except Exception:
                            pass
            self._proc = None
        if self._log_file is not None:
            try:
                self._log_file.close()
            except Exception:
                pass
            self._log_file = None
        try:
            self.platform.clear_notifications()
            self.platform.clipboard_write("")
        except Exception:
            pass
