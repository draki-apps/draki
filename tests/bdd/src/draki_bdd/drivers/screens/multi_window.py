"""Page/Screen object for the Multi-Window Studio application across Iced and GPUI."""

from __future__ import annotations

import time

from ...devtools_client import PNG_SIGNATURE
from ..multi_window import MultiWindowAppDriver
from .base import BaseScreen


class MultiWindowScreen(BaseScreen):
    """High-level OOP screen object driving primary and secondary windows via DevTools."""

    def __init__(self, app: MultiWindowAppDriver) -> None:
        super().__init__(app)
        self.mw_app = app

    def launch(self, *, policy: str = "primary", initial: str = "") -> None:
        self.mw_app.launch_multi_window(policy=policy, initial=initial)

    def click_in_window(self, test_id: str, *, window_label: str = "main") -> None:
        self.mw_app.wait_for_node(test_id, visible=True, window_label=window_label)
        self.mw_app.click_node(test_id, window_label=window_label, await_frame=True)

    def open_inspector(self) -> None:
        self.click_in_window("open-inspector-btn", window_label="main")
        self.mw_app.wait_for_window("inspector", require_frame=True)

    def open_notes(self) -> None:
        self.click_in_window("open-notes-btn", window_label="main")
        self.mw_app.wait_for_window("notes", require_frame=True)

    def close_all_secondary(self) -> None:
        self.click_in_window("close-all-btn", window_label="main")

    def navigate_inspector_to_settings(self) -> None:
        self.click_in_window("nav-inspector-settings-btn", window_label="main")

    def rename_inspector(self) -> None:
        self.click_in_window("rename-inspector-btn", window_label="main")

    def close_notes(self) -> None:
        self.click_in_window("close-notes-btn", window_label="main")

    def increment_inspector_local(self) -> None:
        self.click_in_window("inspector-inc-btn", window_label="inspector")

    def close_notes_from_inside(self) -> None:
        self.click_in_window("notes-close-self-btn", window_label="notes")

    def focus_window(self, label: str) -> None:
        self.mw_app.focus_window(label, await_frame=True)

    def close_window(self, label: str) -> None:
        self.mw_app.close_window(label, await_frame=False)

    def assert_window_labels(self, expected_labels: list[str], *, timeout: float = 10.0) -> None:
        expected_sorted = sorted(expected_labels)
        deadline = time.monotonic() + timeout
        last_labels: list[str] = []
        while time.monotonic() < deadline:
            last_labels = sorted(self.mw_app.windows().labels)
            if last_labels == expected_sorted:
                return
            time.sleep(0.08)
        raise AssertionError(
            f"Expected live DevTools window labels {expected_sorted!r}, got {last_labels!r}"
        )

    def assert_window_nodes_isolated(
        self,
        *,
        window_label: str,
        expected_test_id: str,
        absent_from_window: str,
    ) -> None:
        self.mw_app.wait_for_node(expected_test_id, visible=True, window_label=window_label)
        leaked = [
            n
            for n in self.mw_app.nodes(expected_test_id, window_label=absent_from_window)
            if n.is_visible
        ]
        assert not leaked, (
            f"Expected {expected_test_id!r} to be isolated to window {window_label!r}, "
            f"but it leaked into {absent_from_window!r}: {leaked!r}"
        )

    def assert_window_screenshot_png(self, window_label: str) -> bytes:
        self.mw_app.wait_for_window(window_label, require_frame=True)
        png = self.mw_app.screenshot_bytes(window_label=window_label)
        assert len(png) > 128 and png.startswith(PNG_SIGNATURE), (
            f"Expected valid PNG screenshot for window {window_label!r}, got {len(png)} bytes"
        )
        return png

    def assert_process_exits(self, expected_code: int = 0, *, timeout: float = 12.0) -> None:
        code = self.mw_app.wait_for_exit(timeout=timeout)
        assert code == expected_code, f"Expected exit code {expected_code}, got {code}"

    def assert_process_still_running_without_window(
        self,
        closed_label: str,
        *,
        timeout: float = 10.0,
    ) -> None:
        self.mw_app.wait_for_window_absent(closed_label, timeout=timeout)
        assert self.mw_app.is_running, "Expected multi-window process to remain running"
        health = self.mw_app.health()
        assert health.get("ok") is True, f"Expected StateApi.health ok=True, got {health!r}"
