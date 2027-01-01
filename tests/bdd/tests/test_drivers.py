"""Unit tests for the OOP DevTools clients, cross-backend drivers, and screen objects."""

from __future__ import annotations

import io
import json
import os
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from unittest import mock

from PIL import Image

from draki_bdd import config
from draki_bdd.devtools_client import (
    BaseDevToolsClient,
    DevToolsClient,
    DevToolsError,
    DevToolsWindowNotFoundError,
    LiveNode,
    LiveNodesResponse,
    LiveWindowInfo,
    LiveWindowsResponse,
    WebDevToolsClient,
)
from draki_bdd.drivers import (
    BaseAppDriver,
    DevToolsScreen,
    MultiWindowAppDriver,
    MultiWindowScreen,
    RecordingMetrics,
)


def _make_png(width: int = 128, height: int = 82) -> bytes:
    buf = io.BytesIO()
    Image.new("RGBA", (width, height), (30, 41, 59, 255)).save(buf, format="PNG")
    return buf.getvalue()


FAKE_PNG = _make_png(128, 82)
FAKE_INSPECTOR_PNG = _make_png(104, 84)


class _MockDevToolsServer:
    """In-process HTTP server mimicking the draki-devtools v2 API for client tests."""

    def __init__(self) -> None:
        self.commands: list[dict[str, Any]] = []
        self.windows_payload: dict[str, Any] = {
            "focused_window": "main",
            "windows": [
                {
                    "label": "main",
                    "title": "Draki Demo",
                    "route": "/",
                    "visible": True,
                    "focused": True,
                    "viewport_width": 1280.0,
                    "viewport_height": 820.0,
                    "frame_seq": 4,
                    "page_state_debug": "Home { count: 1 }",
                },
                {
                    "label": "inspector",
                    "title": "Draki Inspector",
                    "route": "/inspector",
                    "visible": True,
                    "focused": False,
                    "viewport_width": 520.0,
                    "viewport_height": 420.0,
                    "frame_seq": 2,
                    "page_state_debug": "Inspector { hits: 3 }",
                },
            ],
        }
        self.nodes_payload: dict[str, Any] = {
            "frame_seq": 4,
            "viewport_width": 1280.0,
            "viewport_height": 820.0,
            "nodes": [
                {
                    "node_id": "page:Home#1",
                    "test_id": "overview-heading",
                    "tag": "Text",
                    "text": "Overview",
                    "window_label": "main",
                    "x": 20.0,
                    "y": 16.0,
                    "width": 200.0,
                    "height": 32.0,
                },
                {
                    "node_id": "page:Inspector#2",
                    "test_id": "inspector-inc-btn",
                    "tag": "Button",
                    "text": "Increment",
                    "window_label": "inspector",
                    "x": 24.0,
                    "y": 80.0,
                    "width": 180.0,
                    "height": 42.0,
                },
            ],
        }
        self.snapshot_payload: dict[str, Any] = {
            "engine": "iced",
            "app_title": "Draki Demo",
            "router": {"pathname": "/", "current_url": "/"},
            "theme": {"mode": "dark", "preference": "dark"},
            "layout_explain": False,
            "style_overrides": {},
            "selected_node": None,
            "anim_debug": {"paused": False, "time_scale": 1.0},
            "page_state_debug": "Home { count: 1 }",
            "recorder": {"frame_count": 3},
            "live_charts": [],
        }

        state = self

        class _Handler(BaseHTTPRequestHandler):
            def _send_json(self, status: int, body: dict[str, Any]) -> None:
                raw = json.dumps(body).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def do_GET(self) -> None:  # noqa: N802
                path, _, query = self.path.partition("?")
                if path == "/api/health":
                    self._send_json(200, {"ok": True, "engine": "iced", "port": state.port})
                elif path == "/api/snapshot":
                    self._send_json(200, state.snapshot_payload)
                elif path == "/api/nodes":
                    self._send_json(200, state.nodes_payload)
                elif path == "/api/windows":
                    self._send_json(200, state.windows_payload)
                elif path == "/api/screenshot":
                    target = "main"
                    for pair in query.split("&"):
                        if pair.startswith("window="):
                            target = pair.split("=", 1)[1]
                    if target == "error-500":
                        self._send_json(500, {"error": "capture backend crashed"})
                        return
                    known = {w["label"] for w in state.windows_payload["windows"]}
                    if target not in known:
                        self._send_json(404, {"error": f"window `{target}` not found"})
                    else:
                        payload = FAKE_INSPECTOR_PNG if target == "inspector" else FAKE_PNG
                        self.send_response(200)
                        self.send_header("Content-Type", "image/png")
                        self.send_header("Content-Length", str(len(payload)))
                        self.end_headers()
                        self.wfile.write(payload)
                elif path == "/api/trace":
                    self._send_json(200, {"frames": [], "events": []})
                else:
                    self._send_json(404, {"error": "not found"})

            def do_POST(self) -> None:  # noqa: N802
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length) if length > 0 else b"{}"
                payload = json.loads(raw.decode("utf-8"))
                if self.path == "/api/command":
                    state.commands.append(payload)
                    self._send_json(200, state.snapshot_payload)
                else:
                    self._send_json(404, {"error": "not found"})

            def log_message(self, format: str, *args: object) -> None:  # noqa: A002
                return

        self._httpd = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        self.port = int(self._httpd.server_address[1])
        self._thread = threading.Thread(target=self._httpd.serve_forever, daemon=True)
        self._thread.start()

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.port}"

    def close(self) -> None:
        self._httpd.shutdown()
        self._httpd.server_close()
        self._thread.join(timeout=2.0)


class _StubDevToolsClient(BaseDevToolsClient):
    """In-memory DevTools client for testing BaseAppDriver & Screen objects deterministically."""

    def __init__(self, engine: str = "gpui") -> None:
        self.engine = engine
        self.commands: list[dict[str, Any]] = []
        self._windows = LiveWindowsResponse(
            focused_window="main",
            windows=[
                LiveWindowInfo(
                    label="main",
                    title="Draki MultiWindow · Main",
                    route="/",
                    visible=True,
                    focused=True,
                    viewport_width=760.0,
                    viewport_height=540.0,
                    frame_seq=3,
                    page_state_debug="Home { last_result: \"ready\" }",
                ),
                LiveWindowInfo(
                    label="inspector",
                    title="Draki MultiWindow · Inspector",
                    route="/inspector",
                    visible=True,
                    focused=False,
                    viewport_width=520.0,
                    viewport_height=420.0,
                    frame_seq=2,
                    page_state_debug="Inspector { hits: 1 }",
                ),
            ],
        )
        self._nodes = LiveNodesResponse(
            frame_seq=3,
            viewport_width=760.0,
            viewport_height=540.0,
            nodes=[
                LiveNode("page:Home#1", "overview-heading", "Text", "Overview", 16, 16, 200, 28, "main"),
                LiveNode("page:Inspector#1", "inspector-inc-btn", "Button", "Inc", 20, 80, 180, 42, "inspector"),
            ],
        )
        self._snapshot: dict[str, Any] = {
            "engine": engine,
            "router": {"pathname": "/"},
            "theme": {"mode": "dark"},
            "layout_explain": False,
            "style_overrides": {},
            "selected_node": None,
            "anim_debug": {"paused": False, "time_scale": 1.0},
            "page_state_debug": "Home { ready: true }",
            "recorder": {"frame_count": 4},
            "live_charts": [{"id": "chart-1"}],
        }

    def close(self) -> None:
        return

    def health(self) -> dict[str, Any]:
        return {"ok": True, "engine": self.engine, "port": 9229}

    def snapshot(self) -> dict[str, Any]:
        return dict(self._snapshot)

    def nodes(self) -> LiveNodesResponse:
        return self._nodes

    def windows(self) -> LiveWindowsResponse:
        return self._windows

    def screenshot(
        self,
        *,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> bytes:
        del timeout
        if window_label is not None and self._windows.get(window_label) is None:
            raise DevToolsWindowNotFoundError(f"missing window {window_label}")
        return FAKE_PNG

    def command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]:
        entry = dict(payload)
        if await_frame:
            entry["await_frame"] = True
        if timeout_ms is not None:
            entry["timeout_ms"] = timeout_ms
        self.commands.append(entry)
        kind = payload.get("type")
        if kind == "toggle_layout_explain":
            self._snapshot["layout_explain"] = bool(payload["enabled"])
        elif kind == "set_style_override":
            self._snapshot["style_overrides"][payload["node_id"]] = dict(payload["patch"])
        elif kind == "clear_style_override":
            self._snapshot["style_overrides"] = {}
        elif kind == "select_element":
            self._snapshot["selected_node"] = payload.get("node_id")
        elif kind == "anim_set_paused":
            self._snapshot["anim_debug"]["paused"] = bool(payload["paused"])
        elif kind == "anim_set_time_scale":
            self._snapshot["anim_debug"]["time_scale"] = float(payload["scale"])
        elif kind == "anim_reset":
            self._snapshot["anim_debug"] = {"paused": False, "time_scale": 1.0}
        return self.snapshot()

    def trace(self) -> dict[str, Any]:
        return {"frames": [], "events": []}


class _StubAppDriver(BaseAppDriver):
    def __init__(self, client: _StubDevToolsClient) -> None:
        self.engine = client.engine
        self._client = client
        self._running = True

    @property
    def is_running(self) -> bool:
        return self._running

    @property
    def devtools(self) -> BaseDevToolsClient:
        return self._client

    def stop(self) -> None:
        self._running = False

    def save_screenshot(self, path: Path) -> Path | None:
        del path
        return None

    def export_recording(self, *, video_path: Path, trace_path: Path) -> RecordingMetrics:
        del video_path, trace_path
        return RecordingMetrics()

    def read_logs(self) -> str:
        return ""


class DriverAndDevToolsUnitTests(unittest.TestCase):
    def test_http_devtools_client_v2_endpoints_and_high_level_commands(self) -> None:
        srv = _MockDevToolsServer()
        client = DevToolsClient(srv.url)
        try:
            self.assertEqual(client.health()["engine"], "iced")

            wins = client.windows()
            self.assertEqual(wins.focused_window, "main")
            self.assertEqual(wins.labels, ["main", "inspector"])
            self.assertEqual(wins.get("inspector").route, "/inspector")  # type: ignore[union-attr]

            nodes = client.nodes()
            self.assertEqual(len(nodes.for_window("main")), 1)
            self.assertEqual(len(nodes.for_window("inspector")), 1)
            self.assertEqual(nodes.for_window("inspector")[0].test_id, "inspector-inc-btn")

            self.assertEqual(client.screenshot(), FAKE_PNG)
            self.assertEqual(client.screenshot(window_label="inspector"), FAKE_INSPECTOR_PNG)
            with self.assertRaises(DevToolsWindowNotFoundError):
                client.screenshot(window_label="does-not-exist")
            with self.assertRaises(DevToolsError) as err_ctx:
                client.screenshot(window_label="error-500")
            self.assertNotIsInstance(err_ctx.exception, DevToolsWindowNotFoundError)

            client.click_node("inspector-inc-btn", button="right", window_label="inspector", await_frame=True)
            client.type_into("search-input", "你好 rust", clear=True, window_label="main", await_frame=True)
            client.focus_window("inspector", await_frame=True)
            client.close_window("inspector")

            self.assertEqual(
                srv.commands[0],
                {
                    "type": "click_node",
                    "test_id": "inspector-inc-btn",
                    "button": "right",
                    "window_label": "inspector",
                    "await_frame": True,
                },
            )
            self.assertEqual(
                srv.commands[1],
                {
                    "type": "type_into",
                    "test_id": "search-input",
                    "text": "你好 rust",
                    "clear": True,
                    "window_label": "main",
                    "await_frame": True,
                },
            )
            self.assertEqual(
                srv.commands[2],
                {"type": "focus_window", "label": "inspector", "await_frame": True},
            )
            self.assertEqual(srv.commands[3], {"type": "close_window", "label": "inspector"})
        finally:
            client.close()
            srv.close()

    def test_web_devtools_client_mirrors_native_protocol_and_404_semantics(self) -> None:
        recorded_cmds: list[dict[str, Any]] = []

        class _FakePage:
            def evaluate(self, script: str, arg: Any = None) -> Any:
                if "requestAnimationFrame" in script:
                    return None
                fn_name, fn_args = arg
                if fn_name == "health":
                    return json.dumps({"ok": True, "engine": "web", "port": 0})
                if fn_name == "windows":
                    return json.dumps(
                        {
                            "focused_window": "main",
                            "windows": [
                                {
                                    "label": "main",
                                    "title": "Draki Web Showcase",
                                    "route": "/",
                                    "visible": True,
                                    "focused": True,
                                    "viewport_width": 1280.0,
                                    "viewport_height": 900.0,
                                    "frame_seq": 2,
                                }
                            ],
                        }
                    )
                if fn_name == "nodes":
                    return json.dumps(
                        {
                            "frame_seq": 2,
                            "viewport_width": 1280.0,
                            "viewport_height": 900.0,
                            "nodes": [
                                {
                                    "node_id": "page:Home#0",
                                    "test_id": "engine-badge",
                                    "tag": "div",
                                    "text": "Engine: web",
                                    "window_label": "main",
                                    "x": 10.0,
                                    "y": 10.0,
                                    "width": 120.0,
                                    "height": 24.0,
                                }
                            ],
                        }
                    )
                if fn_name == "command":
                    cmd = json.loads(fn_args[0])
                    recorded_cmds.append(cmd)
                    return json.dumps({"engine": "web", "theme": {"mode": "light"}})
                return "{}"

            def screenshot(self, *, type: str = "png") -> bytes:  # noqa: A002
                assert type == "png"
                return FAKE_PNG

        client = WebDevToolsClient(lambda: _FakePage())
        self.assertEqual(client.health(), {"ok": True, "engine": "web", "port": 0})
        self.assertEqual(client.windows().labels, ["main"])
        self.assertEqual(client.nodes().nodes[0].test_id, "engine-badge")
        self.assertEqual(client.screenshot(), FAKE_PNG)
        self.assertEqual(client.screenshot(window_label="main"), FAKE_PNG)
        with self.assertRaises(DevToolsWindowNotFoundError):
            client.screenshot(window_label="missing")

        class _BrokenPage:
            def evaluate(self, script: str, arg: Any = None) -> Any:
                return 12345  # Invalid non-JSON bridge response

        broken_client = WebDevToolsClient(lambda: _BrokenPage())
        with self.assertRaises(DevToolsError):
            broken_client.health()

        snap = client.theme_set("light", await_frame=True)
        self.assertEqual(snap["theme"]["mode"], "light")
        self.assertEqual(recorded_cmds, [{"type": "theme_set", "mode": "light"}])

    def test_devtools_and_multi_window_screens_verify_isolation_and_assertions(self) -> None:
        client = _StubDevToolsClient("gpui")
        driver = _StubAppDriver(client)
        dt_screen = DevToolsScreen(driver)

        dt_screen.assert_health("gpui")
        dt_screen.assert_primary_window(title_contains="Main")
        dt_screen.assert_live_node("overview-heading", window_label="main")
        dt_screen.assert_screenshot_png(window_label="main")
        dt_screen.assert_screenshot_window_not_found("ghost")

        dt_screen.set_layout_explain(True)
        dt_screen.assert_layout_explain(True)
        dt_screen.set_style_override("overview-heading", bg="#1e293b")
        dt_screen.assert_style_override_bg("overview-heading", "#1e293b")
        dt_screen.select_element("overview-heading")
        dt_screen.assert_selected_node("overview-heading")
        dt_screen.set_anim_paused(True)
        dt_screen.set_anim_time_scale(0.5)
        dt_screen.assert_anim_paused(True)
        dt_screen.assert_anim_time_scale(0.5)
        dt_screen.clear_style_overrides()
        dt_screen.assert_no_style_overrides()
        dt_screen.reset_anim_debug()
        dt_screen.assert_anim_paused(False)
        dt_screen.assert_anim_time_scale(1.0)

        # Assert exact wire payloads (including test_id -> node_id resolution & await_frame).
        self.assertEqual(
            client.commands,
            [
                {"type": "toggle_layout_explain", "enabled": True, "await_frame": True},
                {
                    "type": "set_style_override",
                    "node_id": "page:Home#1",
                    "patch": {"border_color": "#38bdf8", "border_width": 2.0, "bg": "#1e293b"},
                    "await_frame": True,
                },
                {"type": "select_element", "node_id": "page:Home#1", "await_frame": True},
                {"type": "anim_set_paused", "paused": True},
                {"type": "anim_set_time_scale", "scale": 0.5},
                {"type": "clear_style_override", "await_frame": True},
                {"type": "anim_reset"},
            ],
        )

        # Verify negative/failure paths on DevToolsScreen fail loudly.
        with self.assertRaises(AssertionError):
            dt_screen.assert_health("iced")
        with self.assertRaises(AssertionError):
            dt_screen.assert_layout_explain(False)
        with self.assertRaises(AssertionError):
            dt_screen.assert_screenshot_window_not_found("main")

        mw_screen = MultiWindowScreen(driver)  # type: ignore[arg-type]
        mw_screen.assert_window_labels(["inspector", "main"])
        mw_screen.assert_window_nodes_isolated(
            window_label="inspector",
            expected_test_id="inspector-inc-btn",
            absent_from_window="main",
        )
        inspector_win = driver.wait_for_window_route("inspector", "/inspector")
        self.assertEqual(inspector_win.title, "Draki MultiWindow · Inspector")
        self.assertIn("hits: 1", driver.wait_for_page_state_contains("hits: 1", window_label="inspector"))

        # Confirm leak detection fails loudly if a secondary node leaks into main.
        client._nodes.nodes.append(
            LiveNode("leak#1", "inspector-inc-btn", "Button", "Inc", 0, 0, 50, 20, "main")
        )
        with self.assertRaisesRegex(AssertionError, "leaked into 'main'"):
            mw_screen.assert_window_nodes_isolated(
                window_label="inspector",
                expected_test_id="inspector-inc-btn",
                absent_from_window="main",
            )

    def test_multi_window_binary_path_resolution(self) -> None:
        with mock.patch.dict(
            os.environ,
            {"DRAKI_BDD_MW_BIN": "", "CARGO_TARGET_DIR": "/tmp/custom-mw"},
            clear=False,
        ):
            self.assertEqual(
                config.default_multi_window_binary_path("iced", platform_name="darwin"),
                Path("/tmp/custom-mw/debug/multi-window-iced"),
            )
            self.assertEqual(
                config.default_multi_window_binary_path("gpui", platform_name="win32"),
                Path("/tmp/custom-mw/debug/multi-window-gpui.exe"),
            )
        with mock.patch.dict(os.environ, {"DRAKI_BDD_MW_BIN": "/opt/mw-custom"}, clear=False):
            custom_driver = MultiWindowAppDriver(engine="iced")
            self.assertEqual(custom_driver.binary_path, Path("/opt/mw-custom"))


if __name__ == "__main__":
    unittest.main()
