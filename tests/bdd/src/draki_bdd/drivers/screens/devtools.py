"""Cross-backend DevTools inspection, control, and verification screen object."""

from __future__ import annotations

import io
from typing import Any

from PIL import Image

from ... import config
from ...devtools_client import (
    PNG_SIGNATURE,
    DevToolsWindowNotFoundError,
    LiveNode,
    LiveWindowInfo,
)
from .base import BaseScreen


class DevToolsScreen(BaseScreen):
    """Unified DevTools operations and assertions identical across Iced, GPUI, and Web."""

    def assert_health(self, expected_engine: str) -> dict[str, Any]:
        data = self.app.health()
        assert data.get("ok") is True, f"Expected health ok=True, got {data!r}"
        assert data.get("engine") == expected_engine, (
            f"Expected health engine={expected_engine!r}, got {data!r}"
        )
        return data

    def assert_primary_window(self, *, title_contains: str | None = None) -> LiveWindowInfo:
        win = self.app.wait_for_window("main", require_frame=True)
        assert win.visible is True, f"Expected primary window visible=True, got {win!r}"
        assert win.viewport_width > 100.0 and win.viewport_height > 100.0, (
            f"Expected positive primary window viewport dimensions, got {win!r}"
        )
        if title_contains is not None:
            assert title_contains in win.title, (
                f"Expected primary window title to contain {title_contains!r}, got {win.title!r}"
            )
        return win

    def assert_live_node(
        self,
        test_id: str,
        *,
        window_label: str = "main",
        timeout: float = config.UI_TIMEOUT,
    ) -> LiveNode:
        node = self.app.wait_for_node(test_id, visible=True, window_label=window_label, timeout=timeout)
        assert node.node_id, f"Expected non-empty node_id for {test_id!r}: {node!r}"
        assert node.window_label == window_label, (
            f"Expected window_label={window_label!r} for {test_id!r}, got {node.window_label!r}"
        )
        return node

    def assert_screenshot_png(self, *, window_label: str | None = None) -> bytes:
        png = self.app.screenshot_bytes(window_label=window_label)
        assert png.startswith(PNG_SIGNATURE), (
            f"Expected valid PNG signature for window={window_label!r}, got {png[:16]!r}"
        )
        with Image.open(io.BytesIO(png)) as img:
            img.load()
            assert img.format == "PNG", f"Expected PNG format, got {img.format!r}"
            width, height = img.size
            assert width > 64 and height > 64, (
                f"Expected non-trivial screenshot dimensions for window={window_label!r}, "
                f"got {width}x{height}"
            )
            if window_label is not None:
                win = self.app.windows().get(window_label)
                if win is not None and win.viewport_width > 0 and win.viewport_height > 0:
                    expected_ratio = win.viewport_width / win.viewport_height
                    actual_ratio = width / height
                    assert abs(actual_ratio - expected_ratio) < 0.25, (
                        f"Screenshot {width}x{height} (ratio {actual_ratio:.2f}) does not match "
                        f"window {window_label!r} viewport "
                        f"{win.viewport_width}x{win.viewport_height} (ratio {expected_ratio:.2f})"
                    )
        return png

    def assert_screenshot_window_not_found(self, window_label: str) -> None:
        try:
            self.app.screenshot_bytes(window_label=window_label)
        except DevToolsWindowNotFoundError:
            return
        raise AssertionError(
            f"Expected DevToolsWindowNotFoundError (404) for unknown window {window_label!r}, "
            "but screenshot succeeded"
        )

    def set_theme(self, mode: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.theme_set(mode, await_frame=await_frame)

    def router_push(self, url: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.router_push(url, await_frame=await_frame)

    def router_back(self, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.router_back(await_frame=await_frame)

    def router_forward(self, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.router_forward(await_frame=await_frame)

    def set_layout_explain(self, enabled: bool, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.toggle_layout_explain(enabled, await_frame=await_frame)

    def assert_layout_explain(self, expected: bool) -> None:
        snap = self.app.snapshot()
        actual = bool(snap.get("layout_explain"))
        assert actual is expected, f"Expected layout_explain={expected}, got {actual}"

    def set_style_override(
        self,
        test_id: str,
        *,
        bg: str | None = None,
        border_color: str = "#38bdf8",
        border_width: float = 2.0,
        opacity: float | None = None,
        await_frame: bool = True,
    ) -> LiveNode:
        node = self.app.wait_for_node(test_id)
        patch: dict[str, Any] = {
            "border_color": border_color,
            "border_width": border_width,
        }
        if bg is not None:
            patch["bg"] = bg
        if opacity is not None:
            patch["opacity"] = opacity
        self.app.devtools.set_style_override(node.node_id, patch, await_frame=await_frame)
        return node

    def clear_style_overrides(self, *, await_frame: bool = True) -> dict[str, Any]:
        return self.app.devtools.clear_style_override(await_frame=await_frame)

    def assert_style_override_bg(self, test_id: str, expected_bg: str) -> None:
        node = self.app.wait_for_node(test_id)
        snap = self.app.snapshot()
        overrides = snap.get("style_overrides", {})
        patch = overrides.get(node.node_id)
        assert patch is not None, f"No style override recorded for {node.node_id} ({overrides})"
        assert patch.get("bg") == expected_bg, f"Expected bg={expected_bg!r}, got {patch!r}"

    def assert_no_style_overrides(self) -> None:
        snap = self.app.snapshot()
        overrides = snap.get("style_overrides", {})
        assert overrides == {}, f"Expected empty style_overrides, got {overrides!r}"

    def select_element(self, test_id: str | None, *, await_frame: bool = True) -> str | None:
        node_id = self.app.wait_for_node(test_id).node_id if test_id is not None else None
        self.app.devtools.select_element(node_id, await_frame=await_frame)
        return node_id

    def assert_selected_node(self, test_id: str | None) -> None:
        expected = self.app.wait_for_node(test_id).node_id if test_id is not None else None
        snap = self.app.snapshot()
        actual = snap.get("selected_node")
        assert actual == expected, f"Expected selected_node={expected!r}, got {actual!r}"

    def set_anim_paused(self, paused: bool) -> dict[str, Any]:
        return self.app.devtools.anim_set_paused(paused)

    def set_anim_time_scale(self, scale: float) -> dict[str, Any]:
        return self.app.devtools.anim_set_time_scale(scale)

    def reset_anim_debug(self) -> dict[str, Any]:
        return self.app.devtools.anim_reset()

    def assert_anim_paused(self, expected: bool) -> None:
        snap = self.app.snapshot()
        actual = bool(snap.get("anim_debug", {}).get("paused"))
        assert actual is expected, f"Expected anim_debug.paused={expected}, got {actual}"

    def assert_anim_time_scale(self, expected: float) -> None:
        snap = self.app.snapshot()
        actual = float(snap.get("anim_debug", {}).get("time_scale", -1.0))
        assert abs(actual - expected) < 1e-3, f"Expected time_scale={expected}, got {actual}"

    def stop_recording(self) -> dict[str, Any]:
        snap = self.app.snapshot()
        if snap.get("recorder", {}).get("recording"):
            if getattr(self.app, "recording_enabled", False):
                self.app.wait_for_recorder_frames(minimum=2, timeout=5.0)
            else:
                try:
                    self.app.wait_for_recorder_frames(minimum=2, timeout=3.0)
                except AssertionError:
                    pass
        res = self.app.devtools.record_stop()
        rec = res.get("recorder")
        if isinstance(rec, dict) and "recording" in rec:
            assert rec.get("recording") is False, (
                f"Expected recorder.recording=False after record_stop, got {rec!r}"
            )
        return res

    def click_node(
        self,
        test_id: str,
        *,
        button: str | None = None,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        self.app.wait_for_node(test_id, visible=True, window_label=window_label)
        return self.app.click_node(
            test_id,
            button=button,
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
        self.app.wait_for_node(input_id, visible=True, window_label=window_label)
        return self.app.focus_input(input_id, window_label=window_label, await_frame=await_frame)

    def type_into(
        self,
        test_id: str,
        text: str,
        *,
        clear: bool = True,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        self.app.wait_for_node(test_id, visible=True, window_label=window_label)
        return self.app.type_into(
            test_id,
            text,
            clear=clear,
            window_label=window_label,
            await_frame=await_frame,
        )
