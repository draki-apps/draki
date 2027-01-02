"""Unit tests for the OOP DevTools clients, cross-backend drivers, and screen objects."""

from __future__ import annotations

import base64
import io
import itertools
import json
import os
import socket
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from typing import Any
from unittest import mock

from PIL import Image

from draki_bdd import config
from draki_bdd.devtools_client import (
    ERR_CODEMAP_ERROR,
    ERR_CODEMAP_MISMATCH,
    ERR_WINDOW_NOT_FOUND,
    BaseDevToolsClient,
    DevToolsClient,
    DevToolsCodeMapError,
    DevToolsCodeMapMismatchError,
    DevToolsError,
    DevToolsWindowNotFoundError,
    InspectNode,
    InspectResponse,
    LayoutAnomaly,
    LiveNode,
    LiveNodesResponse,
    LiveWindowInfo,
    LiveWindowsResponse,
    SourceLocation,
    normalize_windows_pipe_name,
    symbolize_inspect_response,
)
from draki_bdd.drivers import (
    BaseAppDriver,
    DevToolsScreen,
    MultiWindowAppDriver,
    MultiWindowScreen,
    NativeAppDriver,
    RecordingMetrics,
)


def _make_png(width: int = 128, height: int = 82) -> bytes:
    buf = io.BytesIO()
    Image.new("RGBA", (width, height), (30, 41, 59, 255)).save(buf, format="PNG")
    return buf.getvalue()


FAKE_PNG = _make_png(128, 82)
FAKE_INSPECTOR_PNG = _make_png(104, 84)


_MOCK_SOCK_SEQ = itertools.count(1)


class _MockDevToolsServer:
    """In-process NDJSON JSON-RPC 2.0 server mimicking draki-devtools for client tests."""

    def __init__(self, *, transport: str = "ipc", read_only: bool = False) -> None:
        self.calls: list[tuple[str, dict[str, Any]]] = []
        self.read_only = read_only
        self._lock = threading.Lock()
        self._conns: set[socket.socket] = set()
        self._workers: list[threading.Thread] = []
        self._thread: threading.Thread | None = None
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

        self.inspect_payload: dict[str, Any] = {
            "engine": "iced",
            "build_id": 0x1122334455667788,
            "build_id_hex": "1122334455667788",
            "codemap_status": "none",
            "codemap_error": None,
            "symbolized": False,
            "anomaly_count": 1,
            "frame_seq": 4,
            "viewport_width": 1280.0,
            "viewport_height": 820.0,
            "nodes": [
                {
                    "index": 0,
                    "uid": 1,
                    "loop_key": None,
                    "parent_idx": None,
                    "children": [1],
                    "depth": 0,
                    "node_id": "uid:1",
                    "test_id": "panel",
                    "scope": None,
                    "tag": None,
                    "text": None,
                    "window_label": "main",
                    "x": 0.0,
                    "y": 0.0,
                    "width": 100.0,
                    "height": 60.0,
                    "clip_children": True,
                    "source": None,
                    "component_stack": [],
                    "class_name": None,
                    "props": {},
                    "anomalies": {
                        "clipped": False,
                        "overflow_x": 0.0,
                        "overflow_y": 0.0,
                        "zero_size": False,
                    },
                },
                {
                    "index": 1,
                    "uid": 2,
                    "loop_key": "0",
                    "parent_idx": 0,
                    "children": [],
                    "depth": 1,
                    "node_id": "uid:2[0]",
                    "test_id": "badge",
                    "scope": None,
                    "tag": None,
                    "text": "Overflowing",
                    "window_label": "main",
                    "x": 0.0,
                    "y": 0.0,
                    "width": 160.0,
                    "height": 24.0,
                    "clip_children": False,
                    "source": None,
                    "component_stack": [],
                    "class_name": None,
                    "props": {},
                    "anomalies": {
                        "clipped": True,
                        "overflow_x": 60.0,
                        "overflow_y": 0.0,
                        "zero_size": False,
                    },
                },
            ],
        }
        self.inspect_strict_error: tuple[int, str] | None = None

        self._stop = threading.Event()
        self._sock_path: Path | None = None
        use_tcp = transport == "tcp" or sys.platform == "win32"
        if use_tcp:
            self._server_sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            self._server_sock.bind(("127.0.0.1", 0))
            port = int(self._server_sock.getsockname()[1])
            self.endpoint = f"tcp://127.0.0.1:{port}"
        else:
            raw_tmp = tempfile.gettempdir()
            sock_dir = Path(raw_tmp) if len(raw_tmp) <= 60 else Path("/tmp")
            self._sock_path = sock_dir / f"dm-{os.getpid()}-{next(_MOCK_SOCK_SEQ)}.sock"
            self._server_sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                self._server_sock.bind(str(self._sock_path))
            except OSError:
                self._server_sock.close()
                self._sock_path.unlink(missing_ok=True)
                raise
            self.endpoint = f"ipc://{self._sock_path}"
        try:
            self._server_sock.listen(8)
            self._server_sock.settimeout(0.1)
        except OSError:
            self.close()
            raise
        self._thread = threading.Thread(target=self._accept_loop, daemon=True)
        self._thread.start()

    def _accept_loop(self) -> None:
        while not self._stop.is_set():
            try:
                conn, _ = self._server_sock.accept()
            except TimeoutError:
                continue
            except OSError:
                break
            conn.settimeout(0.2)
            worker = threading.Thread(target=self._serve_conn, args=(conn,), daemon=True)
            with self._lock:
                self._conns.add(conn)
                self._workers.append(worker)
            worker.start()

    def drop_active_connections(self) -> None:
        """Close all currently accepted client sockets to test reconnect-on-EOF."""
        with self._lock:
            active = list(self._conns)
        for conn in active:
            try:
                conn.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                conn.close()
            except OSError:
                pass

    def _dispatch(self, req: dict[str, Any]) -> dict[str, Any]:
        if req.get("jsonrpc") != "2.0" or "id" not in req:
            return {
                "jsonrpc": "2.0",
                "id": req.get("id"),
                "error": {"code": -32600, "message": "invalid jsonrpc 2.0 request"},
            }
        req_id = req["id"]
        method = str(req.get("method", ""))
        params = dict(req.get("params") or {})
        with self._lock:
            self.calls.append((method, params))

        if method == "StateApi.health":
            caps = ["inspect", "diagnostics", "screenshot", "watch_snapshots", "watch_inspect"]
            if not self.read_only:
                caps.extend(["control", "recorder", "export"])
            return {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "return": {
                        "ok": True,
                        "engine": "iced",
                        "endpoint": self.endpoint,
                        "mode": "read_only" if self.read_only else "control",
                        "build_id": 0x1122334455667788,
                        "build_id_hex": "1122334455667788",
                        "codemap_status": "none",
                        "pid": os.getpid(),
                        "app_title": "Draki Demo",
                        "protocol_version": "1.0.0",
                        "uptime_ms": 120,
                        "window_count": len(self.windows_payload["windows"]),
                        "capabilities": caps,
                    }
                },
            }
        if method == "StateApi.snapshot":
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": self.snapshot_payload}}
        if method == "StateApi.nodes":
            target = params.get("window_label")
            payload = dict(self.nodes_payload)
            if target is not None:
                payload["nodes"] = [n for n in payload["nodes"] if n.get("window_label") == target]
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": payload}}
        if method == "StateApi.diagnostics":
            return {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "return": {
                        "uptime_ms": 120,
                        "frame_count": 4,
                        "fps": 60.0,
                        "avg_frame_ms": 16.0,
                        "p95_frame_ms": 16.5,
                        "max_frame_ms": 17.0,
                        "slow_frame_count": 0,
                        "jank_threshold_ms": 16.6666666667,
                        "total_live_nodes": len(self.nodes_payload["nodes"]),
                        "window_count": len(self.windows_payload["windows"]),
                        "active_subscribers": 0,
                        "pending_commands": 0,
                        "recorder_bytes": 0,
                    }
                },
            }
        if method == "StateApi.inspect":
            target = params.get("window_label")
            if target is not None:
                known = {w["label"] for w in self.windows_payload["windows"]}
                if target not in known:
                    return {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {"code": ERR_WINDOW_NOT_FOUND, "message": f"window `{target}` not found"},
                    }
            if params.get("strict") and self.inspect_strict_error is not None:
                code, msg = self.inspect_strict_error
                return {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": code, "message": msg},
                }
            payload = dict(self.inspect_payload)
            if target is not None:
                payload["nodes"] = [n for n in payload["nodes"] if n.get("window_label") == target]
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": payload}}
        if method == "StateApi.windows":
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": self.windows_payload}}
        if method == "StateApi.trace":
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": {"frames": [], "events": []}}}
        if method == "StateApi.screenshot":
            target = params.get("window_label") or "main"
            if target == "error-500":
                return {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32002, "message": "capture backend crashed"},
                }
            known = {w["label"] for w in self.windows_payload["windows"]}
            if target not in known:
                return {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": ERR_WINDOW_NOT_FOUND, "message": f"window `{target}` not found"},
                }
            payload = FAKE_INSPECTOR_PNG if target == "inspector" else FAKE_PNG
            return {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "return": {
                        "width": 104 if target == "inspector" else 128,
                        "height": 84 if target == "inspector" else 82,
                        "byte_len": len(payload),
                        "png_base64": base64.b64encode(payload).decode("ascii"),
                    }
                },
            }
        if method.startswith("ControlApi.") and not self.read_only:
            return {"jsonrpc": "2.0", "id": req_id, "result": {"return": self.snapshot_payload}}
        return {
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {"code": -32601, "message": f"method not found: {method}"},
        }

    def _serve_conn(self, conn: socket.socket) -> None:
        try:
            with conn:
                buf = bytearray()
                while not self._stop.is_set():
                    try:
                        chunk = conn.recv(65536)
                    except TimeoutError:
                        continue
                    except OSError:
                        break
                    if not chunk:
                        break
                    buf.extend(chunk)
                    while True:
                        nl = buf.find(b"\n")
                        if nl == -1:
                            break
                        line = bytes(buf[:nl])
                        del buf[: nl + 1]
                        if not line.strip():
                            continue
                        req = json.loads(line.decode("utf-8"))
                        resp = self._dispatch(req)
                        conn.sendall(json.dumps(resp).encode("utf-8") + b"\n")
        finally:
            with self._lock:
                self._conns.discard(conn)

    def close(self) -> None:
        self._stop.set()
        try:
            self._server_sock.close()
        except OSError:
            pass
        self.drop_active_connections()
        if self._thread is not None:
            self._thread.join(timeout=2.0)
        with self._lock:
            workers = list(self._workers)
        for worker in workers:
            worker.join(timeout=2.0)
        if self._sock_path is not None:
            try:
                self._sock_path.unlink(missing_ok=True)
            except OSError:
                pass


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
            "recorder": {"recording": True, "frame_count": 4},
            "live_charts": [{"id": "chart-1"}],
        }

    def close(self) -> None:
        return

    def health(self) -> dict[str, Any]:
        return {"ok": True, "engine": self.engine, "port": 9229}

    def snapshot(self) -> dict[str, Any]:
        return dict(self._snapshot)

    def nodes(self, *, window_label: str | None = None) -> LiveNodesResponse:
        if window_label is None:
            return self._nodes
        return LiveNodesResponse(
            frame_seq=self._nodes.frame_seq,
            viewport_width=self._nodes.viewport_width,
            viewport_height=self._nodes.viewport_height,
            nodes=self._nodes.for_window(window_label),
            build_id=self._nodes.build_id,
            build_id_hex=self._nodes.build_id_hex,
        )

    def diagnostics(self) -> dict[str, Any]:
        return {
            "uptime_ms": 100,
            "frame_count": 3,
            "fps": 60.0,
            "avg_frame_ms": 16.0,
            "p95_frame_ms": 16.0,
            "max_frame_ms": 16.0,
            "slow_frame_count": 0,
            "jank_threshold_ms": 16.6666666667,
            "total_live_nodes": len(self._nodes.nodes),
            "window_count": len(self._windows.windows),
            "active_subscribers": 0,
            "pending_commands": 0,
            "recorder_bytes": 0,
        }

    def inspect(
        self,
        *,
        window_label: str | None = None,
        strict: bool = False,
    ) -> InspectResponse:
        del strict
        if window_label is not None and self._windows.get(window_label) is None:
            raise DevToolsWindowNotFoundError(f"missing window {window_label}")
        nodes = [
            InspectNode(
                index=i,
                uid=i + 1,
                loop_key=n.loop_key,
                parent_idx=n.parent_idx,
                children=[],
                depth=0,
                node_id=n.node_id,
                test_id=n.test_id,
                scope=None,
                tag=n.tag,
                text=n.text,
                window_label=n.window_label,
                x=n.x,
                y=n.y,
                width=n.width,
                height=n.height,
            )
            for i, n in enumerate(self._nodes.for_window(window_label))
        ]
        return InspectResponse(
            engine=self.engine,
            build_id=self._nodes.build_id,
            build_id_hex=self._nodes.build_id_hex,
            codemap_status="none",
            codemap_error=None,
            symbolized=False,
            anomaly_count=0,
            frame_seq=self._nodes.frame_seq,
            viewport_width=self._nodes.viewport_width,
            viewport_height=self._nodes.viewport_height,
            nodes=nodes,
        )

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
        elif kind == "record_stop":
            self._snapshot["recorder"] = dict(self._snapshot["recorder"], recording=False)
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
    def test_jsonrpc_ipc_devtools_client_and_high_level_commands(self) -> None:
        self.assertEqual(normalize_windows_pipe_name("draki-1"), r"\\.\pipe\draki-1")
        self.assertEqual(normalize_windows_pipe_name(r"\\.\pipe\draki-2"), r"\\.\pipe\draki-2")
        self.assertEqual(normalize_windows_pipe_name(r"C:\tmp\a.sock"), r"\\.\pipe\C--tmp-a.sock")
        for invalid_pipe in ("", "   ", r"\\.\pipe\\", "///"):
            with self.assertRaisesRegex(ValueError, "empty windows named pipe name"):
                normalize_windows_pipe_name(invalid_pipe)

        for bad_endpoint, pattern in (
            ("http://127.0.0.1:9229", "Unsupported DevTools endpoint scheme"),
            ("tcp://127.0.0.1", "Invalid TCP DevTools endpoint"),
        ):
            bad_client = DevToolsClient(bad_endpoint, timeout=0.5)
            try:
                with self.assertRaisesRegex(DevToolsError, pattern):
                    bad_client.health()
            finally:
                bad_client.close()

        srv = _MockDevToolsServer()
        client = DevToolsClient(srv.endpoint)
        try:
            health = client.health()
            self.assertEqual(health["engine"], "iced")
            self.assertEqual(health["mode"], "control")
            self.assertEqual(health["protocol_version"], "1.0.0")
            self.assertIn("watch_inspect", health["capabilities"])
            self.assertIn("control", health["capabilities"])

            diag = client.diagnostics()
            self.assertEqual(diag["window_count"], 2)
            self.assertEqual(diag["total_live_nodes"], 2)

            wins = client.windows()
            self.assertEqual(wins.focused_window, "main")
            self.assertEqual(wins.labels, ["main", "inspector"])
            self.assertEqual(wins.get("inspector").route, "/inspector")  # type: ignore[union-attr]

            nodes = client.nodes()
            self.assertEqual(len(nodes.for_window("main")), 1)
            self.assertEqual(len(nodes.for_window("inspector")), 1)
            self.assertEqual(nodes.for_window("inspector")[0].test_id, "inspector-inc-btn")

            filtered_nodes = client.nodes(window_label="inspector")
            self.assertEqual(len(filtered_nodes.nodes), 1)
            self.assertEqual(filtered_nodes.nodes[0].window_label, "inspector")

            self.assertEqual(client.screenshot(), FAKE_PNG)
            self.assertEqual(client.screenshot(window_label="inspector"), FAKE_INSPECTOR_PNG)
            with self.assertRaisesRegex(DevToolsWindowNotFoundError, "does-not-exist"):
                client.screenshot(window_label="does-not-exist")
            with self.assertRaisesRegex(DevToolsError, r"-32002.*capture backend crashed") as err_ctx:
                client.screenshot(window_label="error-500")
            self.assertNotIsInstance(err_ctx.exception, DevToolsWindowNotFoundError)

            screenshot_calls = [(m, p) for m, p in srv.calls if m == "StateApi.screenshot"]
            self.assertEqual(
                screenshot_calls[:2],
                [
                    ("StateApi.screenshot", {"inline_base64": True}),
                    ("StateApi.screenshot", {"inline_base64": True, "window_label": "inspector"}),
                ],
            )

            client.click_node("inspector-inc-btn", button="right", window_label="inspector", await_frame=True)
            client.type_into("search-input", "你好 rust", clear=True, window_label="main", await_frame=True)
            client.focus_window("inspector", await_frame=True)
            client.close_window("inspector")
            client.command({"type": "theme_set", "mode": "light"}, await_frame=True, timeout_ms=750)
            with self.assertRaisesRegex(DevToolsError, "Missing command type"):
                client.command({})

            control_calls = [(m, p) for m, p in srv.calls if m.startswith("ControlApi.")]
            self.assertEqual(
                control_calls,
                [
                    (
                        "ControlApi.click_node",
                        {
                            "test_id": "inspector-inc-btn",
                            "button": "right",
                            "window_label": "inspector",
                            "sync": {"await_frame": True},
                        },
                    ),
                    (
                        "ControlApi.type_into",
                        {
                            "test_id": "search-input",
                            "text": "你好 rust",
                            "clear": True,
                            "window_label": "main",
                            "sync": {"await_frame": True},
                        },
                    ),
                    (
                        "ControlApi.focus_window",
                        {"label": "inspector", "sync": {"await_frame": True}},
                    ),
                    ("ControlApi.close_window", {"label": "inspector"}),
                    (
                        "ControlApi.theme_set",
                        {"mode": "light", "sync": {"await_frame": True, "timeout_ms": 750}},
                    ),
                ],
            )

            # Peer disconnect mid-session recovers transparently on the retry attempt.
            srv.drop_active_connections()
            self.assertTrue(client.health()["ok"])
        finally:
            client.close()
            srv.close()

        # ReadOnly server rejects ControlApi calls with JSON-RPC -32601 Method not found.
        ro_srv = _MockDevToolsServer(read_only=True)
        ro_client = DevToolsClient(ro_srv.endpoint, timeout=0.5)
        try:
            self.assertEqual(ro_client.health()["mode"], "read_only")
            with self.assertRaisesRegex(DevToolsError, r"-32601.*method not found"):
                ro_client.command({"type": "theme_set", "mode": "dark"})
        finally:
            ro_client.close()
            ro_srv.close()

        # TCP transport works on Unix too, and a closed endpoint raises a transport DevToolsError.
        tcp_srv = _MockDevToolsServer(transport="tcp")
        tcp_client = DevToolsClient(tcp_srv.endpoint, timeout=0.5)
        try:
            self.assertTrue(tcp_client.health()["ok"])
            tcp_srv.close()
            with self.assertRaisesRegex(DevToolsError, "transport error"):
                tcp_client.health()
        finally:
            tcp_client.close()
            tcp_srv.close()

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
        stopped = dt_screen.stop_recording()
        self.assertFalse(stopped["recorder"]["recording"])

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
                {"type": "record_stop"},
            ],
        )

        # Verify stop_recording fails loudly if recording_enabled=True and < 2 frames captured,
        # or if record_stop leaves recording=True.
        client._snapshot["recorder"] = {"recording": True, "frame_count": 1}
        driver.recording_enabled = True  # type: ignore[attr-defined]
        with (
            mock.patch("draki_bdd.drivers.base.time.sleep"),
            mock.patch(
                "draki_bdd.drivers.base.time.monotonic",
                side_effect=[0.0, 0.1, 10.0],
            ),
            self.assertRaisesRegex(AssertionError, "frame_count >= 2"),
        ):
            dt_screen.stop_recording()
        driver.recording_enabled = False  # type: ignore[attr-defined]
        client._snapshot["recorder"] = {"recording": True, "frame_count": 4}
        with (
            mock.patch.object(
                client,
                "command",
                return_value={"recorder": {"recording": True, "frame_count": 4}},
            ),
            self.assertRaisesRegex(AssertionError, "recording=False"),
        ):
            dt_screen.stop_recording()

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

    def test_inspect_rpc_and_offline_codemap_symbolization(self) -> None:
        srv = _MockDevToolsServer()
        client = DevToolsClient(srv.endpoint)
        try:
            raw = client.inspect()
            self.assertFalse(raw.symbolized)
            self.assertEqual(raw.build_id_hex, "1122334455667788")
            self.assertEqual(raw.codemap_status, "none")
            self.assertEqual(len(raw.nodes), 2)
            self.assertEqual(raw.nodes[0].children, [1])
            self.assertEqual(raw.nodes[1].parent_idx, 0)
            self.assertEqual(raw.nodes[1].loop_key, "0")
            self.assertEqual(raw.nodes[1].node_id, "uid:2[0]")
            self.assertEqual(len(raw.anomalous_nodes()), 1)
            self.assertEqual(
                raw.anomalous_nodes()[0].anomalies,
                LayoutAnomaly(clipped=True, overflow_x=60.0, overflow_y=0.0, zero_size=False),
            )

            # Window filtering + unknown window raises DevToolsWindowNotFoundError.
            self.assertEqual(len(client.inspect(window_label="inspector").nodes), 0)
            with self.assertRaisesRegex(DevToolsWindowNotFoundError, "ghost"):
                client.inspect(window_label="ghost")

            # Strict CodeMap RPC error codes map to typed exceptions.
            srv.inspect_strict_error = (ERR_CODEMAP_MISMATCH, "build_id mismatch")
            with self.assertRaisesRegex(DevToolsCodeMapMismatchError, "build_id mismatch"):
                client.inspect(strict=True)
            srv.inspect_strict_error = (ERR_CODEMAP_ERROR, "codemap unreadable")
            with self.assertRaisesRegex(DevToolsCodeMapError, "codemap unreadable") as cm_err:
                client.inspect(strict=True)
            self.assertNotIsInstance(cm_err.exception, DevToolsCodeMapMismatchError)

            # Offline symbolization joins by uid after validating buildId (using real @draki/core schema).
            codemap = {
                "version": 1,
                "engine": "iced",
                "buildId": "1122334455667788",
                "nodes": [
                    {
                        "uid": 1,
                        "id": "page:Home#0",
                        "scope": "page:Home",
                        "tag": "ScrollArea",
                        "source": {"file": "app/page.tsx", "line": 12, "col": 5},
                        "componentStack": ["HomePage"],
                        "className": "overflow-hidden w-[100px]",
                        "props": {"width": "100"},
                        "clipChildren": True,
                    },
                    {
                        "uid": 2,
                        "id": "page:Home#1",
                        "scope": "page:Home",
                        "tag": "Text",
                        "testId": "badge",
                        "source": {"file": "app/page.tsx", "line": 14, "col": 9},
                        "componentStack": ["HomePage", "Badge"],
                        "props": {},
                    },
                ],
            }
            with tempfile.TemporaryDirectory() as tmp:
                cm_path = Path(tmp) / "demo.draki-codemap.json"
                cm_path.write_text(json.dumps(codemap), encoding="utf-8")
                sym = symbolize_inspect_response(raw, cm_path)

            self.assertTrue(sym.symbolized)
            self.assertEqual(sym.engine, "iced")
            self.assertEqual(sym.anomaly_count, 1)
            self.assertEqual(sym.codemap_status, "loaded")
            badge = sym.find_by_test_id("badge")
            self.assertIsNotNone(badge)
            assert badge is not None
            self.assertEqual(badge.index, 1)
            self.assertEqual(badge.node_id, "page:Home#1[0]")
            self.assertEqual(badge.scope, "page:Home")
            self.assertEqual(badge.tag, "Text")
            self.assertEqual(badge.source, SourceLocation(file="app/page.tsx", line=14, col=9))
            self.assertEqual(badge.component_stack, ("HomePage", "Badge"))
            self.assertTrue(badge.anomalies.clipped)

            # Offline mismatch degrades gracefully by default and raises under strict=True.
            wrong_cm = dict(codemap, buildId="deadbeefcafebabe")
            degraded = symbolize_inspect_response(raw, wrong_cm)
            self.assertFalse(degraded.symbolized)
            self.assertEqual(degraded.codemap_status, "build_id_mismatch")
            self.assertIn("deadbeefcafebabe", degraded.codemap_error or "")
            with self.assertRaisesRegex(
                DevToolsCodeMapMismatchError,
                r"1122334455667788.*deadbeefcafebabe",
            ):
                symbolize_inspect_response(raw, wrong_cm, strict=True)

            # Non-object CodeMap root degrades to "error" or raises DevToolsCodeMapError in strict mode.
            bad_root = symbolize_inspect_response(raw, [])  # type: ignore[arg-type]
            self.assertFalse(bad_root.symbolized)
            self.assertEqual(bad_root.codemap_status, "error")
            with self.assertRaisesRegex(DevToolsCodeMapError, "must be an object"):
                symbolize_inspect_response(raw, [], strict=True)  # type: ignore[arg-type]
        finally:
            client.close()
            srv.close()

    def test_default_codemap_resolution_and_native_driver_launch_env(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_bin = root / "target" / "debug" / "showcase-gpui"
            fake_bin.parent.mkdir(parents=True, exist_ok=True)
            fake_bin.write_bytes(b"")

            # Missing sidecar returns None.
            self.assertIsNone(config.resolve_default_codemap_path("gpui", fake_bin, repo_root=root))

            # Once sidecar exists, resolver finds it deterministically (and handles .exe stems).
            sidecar = root / "examples" / "showcase-gpui" / ".draki" / "gpui" / "showcase-gpui.draki-codemap.json"
            sidecar.parent.mkdir(parents=True, exist_ok=True)
            sidecar.write_text('{"version":1,"buildId":"0000000000000001","nodes":[]}', encoding="utf-8")
            self.assertEqual(
                config.resolve_default_codemap_path("gpui", fake_bin, repo_root=root),
                sidecar,
            )
            self.assertEqual(
                config.resolve_default_codemap_path("gpui", Path("showcase-gpui.exe"), repo_root=root),
                sidecar,
            )

            # NativeAppDriver.launch() auto-injects DRAKI_CODEMAP when unset and respects ambient overrides.
            captured_envs: list[dict[str, str]] = []

            class _FakeProc:
                pid = 4242

                def poll(self) -> int | None:
                    return None

            def _fake_popen(cmd: list[str], **kwargs: Any) -> _FakeProc:
                del cmd
                captured_envs.append(dict(kwargs["env"]))
                return _FakeProc()

            fake_platform = mock.MagicMock()
            fake_platform.uses_notification_log_env = False
            fake_platform.wait_for_window.return_value = mock.MagicMock()

            driver = NativeAppDriver(
                engine="gpui",
                binary_path=fake_bin,
                platform_backend=fake_platform,
                record=False,
            )
            try:
                with (
                    mock.patch.object(config, "resolve_default_codemap_path", return_value=sidecar),
                    mock.patch("subprocess.Popen", side_effect=_fake_popen),
                    mock.patch.object(driver, "_wait_for_health"),
                    mock.patch.object(driver, "_wait_for_first_frame"),
                    mock.patch.object(driver, "wait_until_layout_stable"),
                ):
                    clean_env = {k: v for k, v in os.environ.items() if k != "DRAKI_CODEMAP"}
                    with mock.patch.dict(os.environ, clean_env, clear=True):
                        driver.launch(title_hint="Test", timeout=1.0)
                    driver._proc = None
                    driver.stop()
                    with mock.patch.dict(
                        os.environ, {"DRAKI_CODEMAP": "/custom/override.json"}, clear=False
                    ):
                        driver.launch(title_hint="Test", timeout=1.0)
            finally:
                driver._proc = None
                driver.stop()

            self.assertEqual(captured_envs[0].get("DRAKI_CODEMAP"), str(sidecar))
            self.assertEqual(captured_envs[1].get("DRAKI_CODEMAP"), "/custom/override.json")

    def test_descendant_container_text_resolution_and_multi_window_focus_settle(self) -> None:
        # 1. Container wrapper (`text=None`) resolves visible descendant `<Text>` (including multi-hop)
        #    via `parent_idx` while empty `<Input>` (`text=""`) short-circuits without leaking children
        #    and invisible/other-window nodes are ignored.
        nodes_res = LiveNodesResponse(
            frame_seq=3,
            viewport_width=1280.0,
            viewport_height=800.0,
            nodes=[
                LiveNode(
                    node_id="u:557",
                    test_id="parity-motion-anchor-bottom",
                    tag="Container",
                    text=None,
                    x=100.0,
                    y=300.0,
                    width=320.0,
                    height=24.0,
                    window_label="main",
                    parent_idx=None,
                ),
                LiveNode(
                    node_id="u:558",
                    test_id=None,
                    tag="Container",
                    text=None,
                    x=105.0,
                    y=302.0,
                    width=200.0,
                    height=20.0,
                    window_label="main",
                    parent_idx=0,
                ),
                LiveNode(
                    node_id="u:559",
                    test_id=None,
                    tag="Text",
                    text="Anchor Bottom · VISIBLE",
                    x=110.0,
                    y=304.0,
                    width=180.0,
                    height=16.0,
                    window_label="main",
                    parent_idx=1,
                ),
                LiveNode(
                    node_id="u:560",
                    test_id=None,
                    tag="Text",
                    text="Hidden Ghost",
                    x=110.0,
                    y=304.0,
                    width=0.0,
                    height=0.0,
                    window_label="main",
                    parent_idx=0,
                ),
                LiveNode(
                    node_id="u:561",
                    test_id=None,
                    tag="Text",
                    text="Other Window Leak",
                    x=110.0,
                    y=304.0,
                    width=120.0,
                    height=16.0,
                    window_label="inspector",
                    parent_idx=0,
                ),
                LiveNode(
                    node_id="u:562",
                    test_id="empty-input",
                    tag="Input",
                    text="",
                    x=100.0,
                    y=340.0,
                    width=200.0,
                    height=28.0,
                    window_label="main",
                    parent_idx=None,
                ),
                LiveNode(
                    node_id="u:563",
                    test_id=None,
                    tag="Text",
                    text="Input Child Should Not Leak",
                    x=104.0,
                    y=344.0,
                    width=120.0,
                    height=16.0,
                    window_label="main",
                    parent_idx=5,
                ),
            ],
        )
        client = _StubDevToolsClient()
        client._nodes = nodes_res
        drv = _StubAppDriver(client)
        self.assertEqual(
            drv.wait_for_text("parity-motion-anchor-bottom", "Anchor Bottom · VISIBLE"),
            "Anchor Bottom · VISIBLE",
        )
        self.assertEqual(drv.wait_for_text("empty-input", ""), "")

        # 2. MultiWindowAppDriver.focus_window recovers when a late X11 FocusIn from `"notes"`
        #    transiently overwrites `focused_window` after an initial `"inspector"` poll (resetting
        #    `stable_hits` back to 0), and skips polling when `await_frame=False`.
        observed_focus = iter(["inspector", "notes", "notes", "notes", "inspector", "inspector"])
        windows_polls = 0

        class _FlappingFocusClient(_StubDevToolsClient):
            def windows(self) -> LiveWindowsResponse:
                nonlocal windows_polls
                windows_polls += 1
                return LiveWindowsResponse(
                    focused_window=next(observed_focus, "inspector"),
                    windows=[],
                )

        clock = 0.0

        def _advance_clock(dt: float) -> None:
            nonlocal clock
            clock += float(dt)

        focus_client = _FlappingFocusClient(engine="iced")
        mw = MultiWindowAppDriver(engine="iced", platform_backend=mock.MagicMock())
        mw.client = focus_client  # type: ignore[assignment]
        with (
            mock.patch("draki_bdd.drivers.multi_window.time.sleep", side_effect=_advance_clock),
            mock.patch("draki_bdd.drivers.base.time.sleep", side_effect=_advance_clock),
            mock.patch(
                "draki_bdd.drivers.multi_window.time.monotonic",
                side_effect=lambda: clock,
            ),
        ):
            res = mw.focus_window("inspector", await_frame=True)
            self.assertEqual(res["engine"], "iced")
            self.assertEqual(windows_polls, 6)
            mw.focus_window("main", await_frame=False)
            self.assertEqual(windows_polls, 6)

        self.assertEqual(
            focus_client.commands,
            [
                {"type": "focus_window", "label": "inspector", "await_frame": True},
                {"type": "focus_window", "label": "inspector"},
                {"type": "focus_window", "label": "main"},
            ],
        )


if __name__ == "__main__":
    unittest.main()
