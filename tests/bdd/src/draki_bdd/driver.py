"""Object-oriented driver for launching, interacting with, and recording Draki apps."""

from __future__ import annotations

import os
import signal
import socket
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import config
from .devtools_client import DevToolsClient, LiveNode, LiveNodesResponse
from .platform_backend import PlatformBackend, WindowGeometry, create_platform_backend

_ACTIVE_DRIVERS: list[DrakiAppDriver] = []


def cleanup_registered_drivers() -> None:
    """Terminate any lingering Draki app processes on teardown or signal."""
    for driver in list(_ACTIVE_DRIVERS):
        try:
            driver.stop()
        except Exception:
            pass
    _ACTIVE_DRIVERS.clear()


def _allocate_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


@dataclass
class RecordingMetrics:
    frame_count: int = 0
    click_count: int = 0
    event_count: int = 0
    duration_ms: int = 0
    video_path: Path | None = None
    trace_path: Path | None = None


class DrakiAppDriver:
    """Drives a compiled native Draki application via DevTools + cross-platform OS input."""

    def __init__(
        self,
        *,
        engine: str,
        binary_path: Path | None = None,
        log_path: Path | None = None,
        fps: int = config.RECORD_FPS,
        platform_backend: PlatformBackend | None = None,
    ) -> None:
        self.engine = engine
        self.binary_path = binary_path or config.default_binary_path(engine)
        self.log_path = log_path
        self.fps = fps
        self.platform: PlatformBackend = platform_backend or create_platform_backend()
        # Preserve legacy `.x11` attribute alias for callers/tests.
        self.x11: PlatformBackend = self.platform
        self.port: int = 0
        self.client: DevToolsClient | None = None
        self.window: WindowGeometry | None = None
        self._title_hint: str | None = None
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_file: Any = None

    @property
    def is_running(self) -> bool:
        return self._proc is not None and self._proc.poll() is None

    def launch(
        self,
        *,
        title_hint: str = "Draki",
        timeout: float = config.UI_TIMEOUT,
        extra_env: dict[str, str] | None = None,
    ) -> None:
        if not self.binary_path.is_file():
            raise FileNotFoundError(
                f"Draki {self.engine} binary not found at {self.binary_path}. "
                "Compile the showcase binary before running BDD scenarios."
            )

        self.platform.clear_notifications()
        self._title_hint = title_hint
        self.port = _allocate_free_port()
        export_dir = config.ensure_private_artifacts_dir(config.ARTIFACTS_DIR)
        env = dict(os.environ)
        env["DRAKI_DEVTOOLS"] = "1"
        env["DRAKI_DEVTOOLS_PORT"] = str(self.port)
        env["DRAKI_DEVTOOLS_RECORD"] = "1"
        env["DRAKI_DEVTOOLS_RECORD_FPS"] = str(self.fps)
        env["DRAKI_DEVTOOLS_OVERLAY"] = "1"
        env["DRAKI_DEVTOOLS_EXPORT_DIR"] = str(export_dir)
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
        self.client = DevToolsClient(f"http://127.0.0.1:{self.port}")

        # 1. Prove DevTools HTTP readiness via real TCP/HTTP health probe.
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
        # Iced records frame_seq=1 before first-frame GPU shader compilation completes, so require
        # frame_seq to advance past the initial frame before declaring the layout settled.
        self.wait_until_layout_stable(
            timeout=max(4.0, min(timeout, 8.0)),
            require_frame_advance=(self.engine == "iced"),
        )

    def _ensure_alive(self) -> None:
        if self._proc is not None and self._proc.poll() is not None:
            code = self._proc.returncode
            tail = self.read_logs()[-2000:]
            raise AssertionError(
                f"Draki {self.engine} app exited prematurely with code {code}.\nLog tail:\n{tail}"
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
            f"DevTools health endpoint did not become ready on port {self.port} "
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
            f"App did not report any live tracked nodes via GET /api/nodes "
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

    def nodes(self, test_id: str | None = None) -> list[LiveNode]:
        assert self.client is not None
        self._ensure_alive()
        res = self.client.nodes()
        if test_id is None:
            return res.nodes
        return [n for n in res.nodes if n.test_id == test_id]

    def wait_for_node(
        self,
        test_id: str,
        *,
        nth: int = 0,
        visible: bool = True,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveNode:
        deadline = time.monotonic() + timeout
        last_seen: list[str] = []
        while time.monotonic() < deadline:
            all_nodes = self.nodes()
            matching = [
                n
                for n in all_nodes
                if n.test_id == test_id and (not visible or n.is_visible)
            ]
            if len(matching) > nth:
                return matching[nth]
            last_seen = sorted({n.test_id for n in all_nodes if n.test_id})
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Element data-testid={test_id!r} (nth={nth}, visible={visible}) not found "
            f"within {timeout:.1f}s. Visible test IDs: {last_seen}"
        )

    def wait_until_gone(
        self,
        test_id: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if not matching:
                return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Element data-testid={test_id!r} remained visible after {timeout:.1f}s"
        )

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
        # Allow entrance springs (e.g. boot Collapsible) to begin ticking before sampling.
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
                f"{n.node_id}:{n.test_id}": (n.x, n.y, n.width, n.height)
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
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveNode:
        node = self.wait_for_node(test_id, nth=nth, timeout=timeout)
        settle_deadline = time.monotonic() + 1.0
        while time.monotonic() < settle_deadline:
            time.sleep(0.05)
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if len(matching) <= nth:
                node = self.wait_for_node(test_id, nth=nth, timeout=timeout)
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

    def click(self, test_id: str, *, nth: int = 0, button: int = 1) -> LiveNode:
        node = self._wait_for_stable_node(test_id, nth=nth)
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
        cx, cy = node.center
        self.platform.click(cx, cy, button=button, win=win, client=self.client)
        time.sleep(0.15)
        return node

    def right_click(self, test_id: str, *, nth: int = 0) -> LiveNode:
        return self.click(test_id, nth=nth, button=3)

    def hover(self, test_id: str, *, nth: int = 0) -> LiveNode:
        node = self._wait_for_stable_node(test_id, nth=nth)
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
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
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
        self.platform.press_key(key_combo, client=self.client)
        time.sleep(0.12)

    def scroll_on(self, test_id: str, *, clicks: int) -> None:
        node = self._wait_for_stable_node(test_id)
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
        cx, cy = node.center
        self.platform.scroll(cx, cy, clicks=clicks, win=win, client=self.client)
        time.sleep(0.15)

    def drag_slider(self, test_id: str, fraction: float) -> LiveNode:
        node = self._wait_for_stable_node(test_id)
        win = self.refresh_window()
        self.platform.focus_window(win.wid)
        clamped = max(0.05, min(0.95, fraction))
        cy = node.y + node.height / 2.0
        if self.engine == "gpui":
            # GPUI Slider emits clickable '-' / '+' stepper controls at the left and right edges.
            target_x = (node.x + node.width - 10.0) if clamped >= 0.5 else (node.x + 10.0)
            self.platform.click(target_x, cy, win=win, client=self.client)
        else:
            start_x = node.x + node.width * 0.15
            end_x = node.x + node.width * clamped
            self.platform.drag(start_x, cy, end_x, cy, win=win, client=self.client)
        time.sleep(0.15)
        return node

    def wait_for_text(
        self,
        test_id: str,
        expected: str,
        *,
        contains: bool = False,
        nth: int = 0,
        timeout: float = config.UI_TIMEOUT,
    ) -> str:
        deadline = time.monotonic() + timeout
        last_text: str | None = None
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if len(matching) > nth:
                last_text = matching[nth].text or ""
                if (expected in last_text) if contains else (last_text == expected):
                    return last_text
            time.sleep(config.POLL_INTERVAL)
        mode = "contain" if contains else "equal"
        raise AssertionError(
            f"Expected data-testid={test_id!r} text to {mode} {expected!r} "
            f"within {timeout:.1f}s, got {last_text!r}"
        )

    def wait_for_count(
        self,
        test_id: str,
        expected_count: int,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> list[LiveNode]:
        deadline = time.monotonic() + timeout
        last_count = -1
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            last_count = len(matching)
            if last_count == expected_count:
                return matching
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected {expected_count} visible elements with data-testid={test_id!r} "
            f"within {timeout:.1f}s, got {last_count}"
        )

    def snapshot(self) -> dict[str, Any]:
        assert self.client is not None
        self._ensure_alive()
        return self.client.snapshot()

    def devtools_command(self, payload: dict[str, Any]) -> dict[str, Any]:
        assert self.client is not None
        self._ensure_alive()
        snap = self.client.command(payload)
        time.sleep(0.15)
        return snap

    def wait_for_route(self, pathname: str, *, timeout: float = config.UI_TIMEOUT) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        last_path = None
        while time.monotonic() < deadline:
            snap = self.snapshot()
            last_path = snap.get("router", {}).get("pathname")
            if last_path == pathname:
                return snap
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected route pathname {pathname!r} within {timeout:.1f}s, got {last_path!r}"
        )

    def wait_for_theme(self, mode: str, *, timeout: float = config.UI_TIMEOUT) -> dict[str, Any]:
        deadline = time.monotonic() + timeout
        last_mode = None
        while time.monotonic() < deadline:
            snap = self.snapshot()
            last_mode = snap.get("theme", {}).get("mode")
            if last_mode == mode:
                return snap
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected theme mode {mode!r} within {timeout:.1f}s, got {last_mode!r}"
        )

    def export_recording(
        self,
        *,
        video_path: Path,
        trace_path: Path,
    ) -> RecordingMetrics:
        metrics = RecordingMetrics()
        if self.client is None or not self.is_running:
            return metrics

        # Let any trailing transition/layout settle and flush at least 2 fresh frames
        # after the final assertion so record_stop never cuts off the last visual update.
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

        trace_path.parent.mkdir(parents=True, exist_ok=True)
        try:
            self.client.export_recording(fmt="trace", path=trace_path, draw_cursor=True)
            if trace_path.exists() and trace_path.stat().st_size > 0:
                metrics.trace_path = trace_path
        except Exception as err:
            print(f"[draki-bdd] trace export warning ({self.engine}): {err}")

        if metrics.frame_count > 0:
            video_path.parent.mkdir(parents=True, exist_ok=True)
            try:
                self.client.export_recording(fmt="mp4", path=video_path, draw_cursor=True)
                if video_path.exists() and video_path.stat().st_size > 0:
                    metrics.video_path = video_path
            except Exception as err:
                print(f"[draki-bdd] mp4 export warning ({self.engine}): {err}")
        return metrics

    def save_screenshot(self, path: Path) -> Path | None:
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
