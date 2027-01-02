"""Abstract base driver defining the cross-backend OOP contract for Iced, GPUI, and Web."""

from __future__ import annotations

import time
from abc import ABC, abstractmethod
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .. import config
from ..devtools_client import (
    BaseDevToolsClient,
    LiveNode,
    LiveWindowInfo,
    LiveWindowsResponse,
)


@dataclass
class RecordingMetrics:
    frame_count: int = 0
    click_count: int = 0
    event_count: int = 0
    duration_ms: int = 0
    video_path: Path | None = None
    trace_path: Path | None = None


class BaseAppDriver(ABC):
    """Cross-backend OOP application driver modeled on the system under test.

    Every engine driver (Iced, GPUI, Web, Multi-Window) implements this contract so
    Behave steps and Screen/Page objects share one uniform driver API with zero polling
    loops inside step files.
    """

    engine: str

    @property
    @abstractmethod
    def is_running(self) -> bool: ...

    @property
    @abstractmethod
    def devtools(self) -> BaseDevToolsClient: ...

    def _ensure_alive(self) -> None:
        return

    @abstractmethod
    def stop(self) -> None: ...

    @abstractmethod
    def save_screenshot(self, path: Path) -> Path | None: ...

    @abstractmethod
    def export_recording(
        self,
        *,
        video_path: Path,
        trace_path: Path,
    ) -> RecordingMetrics: ...

    @abstractmethod
    def read_logs(self) -> str: ...

    # ---- Cross-backend DevTools inspection & command APIs ----

    def health(self) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.health()

    def snapshot(self) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.snapshot()

    def nodes(
        self,
        test_id: str | None = None,
        *,
        window_label: str | None = None,
    ) -> list[LiveNode]:
        self._ensure_alive()
        res = self.devtools.nodes()
        items = res.for_window(window_label)
        if test_id is None:
            return items
        return [n for n in items if n.test_id == test_id]

    def visible_node_texts(
        self,
        test_id: str,
        *,
        window_label: str | None = None,
    ) -> list[str]:
        self._ensure_alive()
        return self.devtools.nodes().visible_texts_for(test_id, window_label=window_label)

    def windows(self) -> LiveWindowsResponse:
        self._ensure_alive()
        return self.devtools.windows()

    def screenshot_bytes(self, *, window_label: str | None = None) -> bytes:
        self._ensure_alive()
        return self.devtools.screenshot(window_label=window_label)

    def devtools_command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]:
        self._ensure_alive()
        snap = self.devtools.command(payload, await_frame=await_frame, timeout_ms=timeout_ms)
        if not await_frame:
            time.sleep(0.15)
        return snap

    def click_node(
        self,
        test_id: str,
        *,
        button: str | None = None,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.click_node(
            test_id,
            button=button,
            window_label=window_label,
            await_frame=await_frame,
        )

    def type_into(
        self,
        test_id: str,
        text: str,
        *,
        clear: bool = True,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.type_into(
            test_id,
            text,
            clear=clear,
            window_label=window_label,
            await_frame=await_frame,
        )

    def focus_input(
        self,
        input_id: str,
        *,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.focus_input(
            input_id,
            window_label=window_label,
            await_frame=await_frame,
        )

    def focus_window(self, label: str, *, await_frame: bool = True) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.focus_window(label, await_frame=await_frame)

    def close_window(self, label: str, *, await_frame: bool = False) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.close_window(label, await_frame=await_frame)

    def inject_input(
        self,
        event: dict[str, Any],
        *,
        window_label: str | None = None,
        test_id: str | None = None,
        await_frame: bool = False,
    ) -> dict[str, Any]:
        self._ensure_alive()
        return self.devtools.inject_input(
            event,
            window_label=window_label,
            test_id=test_id,
            await_frame=await_frame,
        )

    # ---- Cross-backend polling waits ----

    def wait_for_node(
        self,
        test_id: str,
        *,
        nth: int = 0,
        visible: bool = True,
        window_label: str | None = None,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveNode:
        deadline = time.monotonic() + timeout
        last_seen: list[str] = []
        while time.monotonic() < deadline:
            all_nodes = self.nodes(window_label=window_label)
            matching = [
                n for n in all_nodes if n.test_id == test_id and (not visible or n.is_visible)
            ]
            if len(matching) > nth:
                return matching[nth]
            last_seen = sorted({n.test_id for n in all_nodes if n.test_id})
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Element data-testid={test_id!r} (nth={nth}, visible={visible}, window={window_label!r}) "
            f"not found within {timeout:.1f}s. Visible test IDs: {last_seen}"
        )

    def wait_until_gone(
        self,
        test_id: str,
        *,
        window_label: str | None = None,
        timeout: float = config.UI_TIMEOUT,
    ) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id, window_label=window_label) if n.is_visible]
            if not matching:
                return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Element data-testid={test_id!r} (window={window_label!r}) remained visible after {timeout:.1f}s"
        )

    def wait_for_text(
        self,
        test_id: str,
        expected: str,
        *,
        contains: bool = False,
        nth: int = 0,
        window_label: str | None = None,
        timeout: float = config.UI_TIMEOUT,
    ) -> str:
        deadline = time.monotonic() + timeout
        last_text: str | None = None
        while time.monotonic() < deadline:
            texts = self.visible_node_texts(test_id, window_label=window_label)
            if len(texts) > nth:
                last_text = texts[nth]
                if (expected in last_text) if contains else (last_text == expected):
                    return last_text
            time.sleep(config.POLL_INTERVAL)
        mode = "contain" if contains else "equal"
        raise AssertionError(
            f"Expected data-testid={test_id!r} (window={window_label!r}) text to {mode} {expected!r} "
            f"within {timeout:.1f}s, got {last_text!r}"
        )

    def wait_for_text_not_equal(
        self,
        test_id: str,
        unexpected: str,
        *,
        nth: int = 0,
        window_label: str | None = None,
        timeout: float = 5.0,
    ) -> str:
        deadline = time.monotonic() + timeout
        last_text: str | None = None
        while time.monotonic() < deadline:
            texts = self.visible_node_texts(test_id, window_label=window_label)
            if len(texts) > nth:
                last_text = texts[nth]
                if last_text != unexpected:
                    return last_text
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected data-testid={test_id!r} text to differ from {unexpected!r}, still {last_text!r}"
        )

    def wait_for_count(
        self,
        test_id: str,
        expected_count: int,
        *,
        window_label: str | None = None,
        timeout: float = config.UI_TIMEOUT,
    ) -> list[LiveNode]:
        deadline = time.monotonic() + timeout
        last_count = -1
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id, window_label=window_label) if n.is_visible]
            last_count = len(matching)
            if last_count == expected_count:
                return matching
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected {expected_count} visible elements with data-testid={test_id!r} "
            f"within {timeout:.1f}s, got {last_count}"
        )

    def wait_for_route(
        self,
        pathname: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> dict[str, Any]:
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

    def wait_for_theme(
        self,
        mode: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> dict[str, Any]:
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

    def wait_for_window(
        self,
        label: str,
        *,
        require_frame: bool = True,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowInfo:
        deadline = time.monotonic() + timeout
        last: LiveWindowsResponse | None = None
        while time.monotonic() < deadline:
            last = self.windows()
            win = last.get(label)
            if win is not None and (not require_frame or win.frame_seq >= 1):
                return win
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected window {label!r} (require_frame={require_frame}) within {timeout:.1f}s, "
            f"got {last!r}"
        )

    def wait_for_window_count(
        self,
        expected: int,
        *,
        at_least: bool = False,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowsResponse:
        deadline = time.monotonic() + timeout
        last: LiveWindowsResponse | None = None
        while time.monotonic() < deadline:
            last = self.windows()
            count = len(last.windows)
            if (count >= expected) if at_least else (count == expected):
                return last
            time.sleep(config.POLL_INTERVAL)
        op = ">=" if at_least else "=="
        raise AssertionError(
            f"Expected live DevTools window count {op} {expected} within {timeout:.1f}s, got {last!r}"
        )

    def wait_for_window_absent(
        self,
        label: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowsResponse:
        deadline = time.monotonic() + timeout
        last: LiveWindowsResponse | None = None
        while time.monotonic() < deadline:
            last = self.windows()
            if last.get(label) is None:
                return last
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected window {label!r} to close within {timeout:.1f}s, still present: {last!r}"
        )

    def wait_for_focused_window(
        self,
        label: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowsResponse:
        deadline = time.monotonic() + timeout
        last: LiveWindowsResponse | None = None
        while time.monotonic() < deadline:
            last = self.windows()
            if last.focused_window == label:
                return last
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected focused window {label!r} within {timeout:.1f}s, got {last!r}"
        )

    def wait_for_window_route(
        self,
        label: str,
        expected_route: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowInfo:
        deadline = time.monotonic() + timeout
        last_route: str | None = None
        while time.monotonic() < deadline:
            win = self.windows().get(label)
            if win is not None:
                last_route = win.route
                if win.route == expected_route:
                    return win
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected window {label!r} route {expected_route!r} within {timeout:.1f}s, got {last_route!r}"
        )

    def wait_for_window_title(
        self,
        label: str,
        expected_title: str,
        *,
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveWindowInfo:
        deadline = time.monotonic() + timeout
        last_title: str | None = None
        while time.monotonic() < deadline:
            win = self.windows().get(label)
            if win is not None:
                last_title = win.title
                if win.title == expected_title:
                    return win
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected window {label!r} title {expected_title!r} within {timeout:.1f}s, got {last_title!r}"
        )

    def wait_for_page_state_contains(
        self,
        snippet: str,
        *,
        window_label: str | None = None,
        timeout: float = 5.0,
    ) -> str:
        deadline = time.monotonic() + timeout
        last_state = ""
        while time.monotonic() < deadline:
            if window_label is not None and window_label != "main":
                win = self.windows().get(window_label)
                last_state = win.page_state_debug if win is not None else ""
            else:
                snap = self.snapshot()
                last_state = str(snap.get("page_state_debug", ""))
            if snippet in last_state:
                return last_state
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected page_state_debug (window={window_label!r}) to contain {snippet!r}, got {last_state!r}"
        )

    def wait_for_recorder_frames(self, minimum: int = 2, *, timeout: float = 6.0) -> int:
        deadline = time.monotonic() + timeout
        last_frames = 0
        while time.monotonic() < deadline:
            snap = self.snapshot()
            last_frames = int(snap.get("recorder", {}).get("frame_count", 0))
            if last_frames >= minimum:
                return last_frames
            time.sleep(0.15)
        raise AssertionError(f"Expected recorder frame_count >= {minimum}, got {last_frames}")

    def wait_for_live_charts(self, minimum: int = 1, *, timeout: float = 5.0) -> int:
        deadline = time.monotonic() + timeout
        last = 0
        while time.monotonic() < deadline:
            snap = self.snapshot()
            last = len(snap.get("live_charts", []))
            if last >= minimum:
                return last
            time.sleep(0.1)
        raise AssertionError(f"Expected at least {minimum} live charts in DevTools snapshot, got {last}")

    def wait_for_scrolled_upward(
        self,
        test_id: str,
        baseline_y: float,
        *,
        index: int = 0,
        timeout: float = 5.0,
    ) -> None:
        deadline = time.monotonic() + timeout
        last_y: float | None = None
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if len(matching) <= index:
                return
            last_y = matching[index].y
            if last_y < baseline_y - 5.0 or (index == 0 and last_y > baseline_y + 20.0):
                return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected item {index} of {test_id!r} to scroll away from y={baseline_y:.1f}px, still y={last_y}"
        )

    def wait_for_width_smaller(
        self,
        test_id: str,
        baseline_width: float,
        *,
        delta_px: float = 20.0,
        timeout: float = 5.0,
    ) -> float:
        deadline = time.monotonic() + timeout
        last_w = baseline_width
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if matching:
                last_w = matching[0].width
                if last_w < baseline_width - delta_px:
                    return last_w
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected {test_id!r} width to shrink below {baseline_width:.1f}px, still {last_w:.1f}px"
        )

    def wait_for_width_larger(
        self,
        test_id: str,
        baseline_width: float,
        *,
        delta_px: float = 20.0,
        timeout: float = 5.0,
    ) -> float:
        deadline = time.monotonic() + timeout
        last_w = baseline_width
        while time.monotonic() < deadline:
            matching = [n for n in self.nodes(test_id) if n.is_visible]
            if matching:
                last_w = matching[0].width
                if last_w > baseline_width + delta_px:
                    return last_w
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected {test_id!r} width to grow above {baseline_width:.1f}px, still {last_w:.1f}px"
        )
