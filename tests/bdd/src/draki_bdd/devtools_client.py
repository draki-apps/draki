"""Typed cross-backend DevTools JSON-RPC 2.0 (IPC) clients for Iced and GPUI."""

from __future__ import annotations

import base64
import json
import os
import socket
import sys
import threading
import time
from abc import ABC, abstractmethod
from dataclasses import dataclass
from pathlib import Path
from typing import Any

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
ERR_WINDOW_NOT_FOUND = -32001
ERR_CODEMAP_ERROR = -32004
ERR_CODEMAP_MISMATCH = -32005


class DevToolsError(RuntimeError):
    """Base error raised when a DevTools endpoint or RPC method fails."""


class DevToolsWindowNotFoundError(DevToolsError):
    """Raised when a requested window label does not exist (JSON-RPC -32001)."""


class DevToolsCodeMapError(DevToolsError):
    """Raised when strict CodeMap loading or validation fails (JSON-RPC -32004)."""


class DevToolsCodeMapMismatchError(DevToolsCodeMapError):
    """Raised when a CodeMap build_id does not match the running binary (JSON-RPC -32005)."""


@dataclass(frozen=True)
class LiveNode:
    node_id: str
    test_id: str | None
    tag: str | None
    text: str | None
    x: float
    y: float
    width: float
    height: float
    window_label: str = "main"
    uid: int = 0
    loop_key: str | None = None
    parent_idx: int | None = None
    clip_children: bool = False

    @property
    def center(self) -> tuple[float, float]:
        return (self.x + self.width / 2.0, self.y + self.height / 2.0)

    @property
    def is_visible(self) -> bool:
        return self.width > 0.5 and self.height > 0.5


@dataclass(frozen=True)
class LiveNodesResponse:
    frame_seq: int
    viewport_width: float
    viewport_height: float
    nodes: list[LiveNode]
    build_id: int = 0
    build_id_hex: str = "0000000000000000"

    def for_window(self, window_label: str | None) -> list[LiveNode]:
        if window_label is None:
            return list(self.nodes)
        return [n for n in self.nodes if n.window_label == window_label]

    def resolved_text_at(self, root_idx: int) -> str:
        """Return `nodes[root_idx].text` when present, or joined visible descendant text."""
        root = self.nodes[root_idx]
        if root.text is not None:
            return root.text
        total = len(self.nodes)
        parts: list[str] = []
        for idx, candidate in enumerate(self.nodes):
            if idx == root_idx or candidate.window_label != root.window_label:
                continue
            if not candidate.is_visible or not candidate.text:
                continue
            cur = candidate.parent_idx
            hops = 0
            while cur is not None and 0 <= cur < total and hops <= total:
                if cur == root_idx:
                    parts.append(candidate.text)
                    break
                cur = self.nodes[cur].parent_idx
                hops += 1
        return " ".join(parts)

    def visible_texts_for(
        self,
        test_id: str,
        *,
        window_label: str | None = None,
    ) -> list[str]:
        """Return resolved text strings for all visible nodes matching `test_id`."""
        return [
            self.resolved_text_at(idx)
            for idx, node in enumerate(self.nodes)
            if node.test_id == test_id
            and (window_label is None or node.window_label == window_label)
            and node.is_visible
        ]


@dataclass(frozen=True)
class SourceLocation:
    file: str
    line: int
    col: int | None = None


@dataclass(frozen=True)
class LayoutAnomaly:
    clipped: bool = False
    overflow_x: float = 0.0
    overflow_y: float = 0.0
    zero_size: bool = False

    @property
    def has_any(self) -> bool:
        return self.clipped or self.zero_size or self.overflow_x > 0.0 or self.overflow_y > 0.0


@dataclass(frozen=True)
class InspectNode:
    index: int
    uid: int
    loop_key: str | None
    parent_idx: int | None
    children: list[int]
    depth: int
    node_id: str
    test_id: str | None
    scope: str | None
    tag: str | None
    text: str | None
    window_label: str
    x: float
    y: float
    width: float
    height: float
    clip_children: bool = False
    source: SourceLocation | None = None
    component_stack: tuple[str, ...] = ()
    class_name: str | None = None
    props: dict[str, str] | None = None
    anomalies: LayoutAnomaly = LayoutAnomaly()


@dataclass(frozen=True)
class InspectResponse:
    engine: str
    build_id: int
    build_id_hex: str
    codemap_status: str
    codemap_error: str | None
    symbolized: bool
    anomaly_count: int
    frame_seq: int
    viewport_width: float
    viewport_height: float
    nodes: list[InspectNode]

    def for_window(self, window_label: str | None) -> list[InspectNode]:
        if window_label is None:
            return list(self.nodes)
        return [n for n in self.nodes if n.window_label == window_label]

    def find_by_test_id(self, test_id: str, *, window_label: str | None = None) -> InspectNode | None:
        for node in self.for_window(window_label):
            if node.test_id == test_id:
                return node
        return None

    def anomalous_nodes(self) -> list[InspectNode]:
        return [n for n in self.nodes if n.anomalies.has_any]


@dataclass(frozen=True)
class LiveWindowInfo:
    label: str
    title: str
    route: str
    visible: bool
    focused: bool
    viewport_width: float
    viewport_height: float
    frame_seq: int
    page_state_debug: str = ""


@dataclass(frozen=True)
class LiveWindowsResponse:
    focused_window: str | None
    windows: list[LiveWindowInfo]

    @property
    def labels(self) -> list[str]:
        return [w.label for w in self.windows]

    def get(self, label: str) -> LiveWindowInfo | None:
        for win in self.windows:
            if win.label == label:
                return win
        return None


def parse_live_nodes_response(data: dict[str, Any]) -> LiveNodesResponse:
    parsed = [
        LiveNode(
            node_id=str(item["node_id"]),
            test_id=item.get("test_id"),
            tag=item.get("tag"),
            text=item.get("text"),
            x=float(item["x"]),
            y=float(item["y"]),
            width=float(item["width"]),
            height=float(item["height"]),
            window_label=str(item.get("window_label") or "main"),
            uid=int(item.get("uid", 0)),
            loop_key=item.get("loop_key"),
            parent_idx=int(item["parent_idx"]) if item.get("parent_idx") is not None else None,
            clip_children=bool(item.get("clip_children", False)),
        )
        for item in data.get("nodes", [])
    ]
    build_id = int(data.get("build_id", 0))
    build_id_hex = str(data.get("build_id_hex") or f"{build_id:016x}")
    return LiveNodesResponse(
        frame_seq=int(data.get("frame_seq", 0)),
        viewport_width=float(data.get("viewport_width", 0.0)),
        viewport_height=float(data.get("viewport_height", 0.0)),
        nodes=parsed,
        build_id=build_id,
        build_id_hex=build_id_hex,
    )


def _parse_source_location(raw: Any) -> SourceLocation | None:
    if not isinstance(raw, dict) or not raw.get("file"):
        return None
    line = raw.get("line")
    if line is None:
        return None
    col = raw.get("col")
    return SourceLocation(
        file=str(raw["file"]),
        line=int(line),
        col=int(col) if col is not None else None,
    )


def _parse_layout_anomaly(raw: Any) -> LayoutAnomaly:
    if not isinstance(raw, dict):
        return LayoutAnomaly()
    return LayoutAnomaly(
        clipped=bool(raw.get("clipped", False)),
        overflow_x=float(raw.get("overflow_x", 0.0)),
        overflow_y=float(raw.get("overflow_y", 0.0)),
        zero_size=bool(raw.get("zero_size", False)),
    )


def parse_inspect_response(data: dict[str, Any]) -> InspectResponse:
    parsed_nodes: list[InspectNode] = []
    for item in data.get("nodes", []):
        props_raw = item.get("props")
        parsed_nodes.append(
            InspectNode(
                index=int(item.get("index", len(parsed_nodes))),
                uid=int(item.get("uid", 0)),
                loop_key=item.get("loop_key"),
                parent_idx=int(item["parent_idx"]) if item.get("parent_idx") is not None else None,
                children=[int(c) for c in item.get("children", [])],
                depth=int(item.get("depth", 0)),
                node_id=str(item.get("node_id", "")),
                test_id=item.get("test_id"),
                scope=item.get("scope"),
                tag=item.get("tag"),
                text=item.get("text"),
                window_label=str(item.get("window_label") or "main"),
                x=float(item.get("x", 0.0)),
                y=float(item.get("y", 0.0)),
                width=float(item.get("width", 0.0)),
                height=float(item.get("height", 0.0)),
                clip_children=bool(item.get("clip_children", False)),
                source=_parse_source_location(item.get("source")),
                component_stack=tuple(str(s) for s in item.get("component_stack", [])),
                class_name=item.get("class_name"),
                props={str(k): str(v) for k, v in props_raw.items()}
                if isinstance(props_raw, dict)
                else None,
                anomalies=_parse_layout_anomaly(item.get("anomalies")),
            )
        )
    build_id = int(data.get("build_id", 0))
    build_id_hex = str(data.get("build_id_hex") or f"{build_id:016x}")
    anomaly_count = int(
        data.get("anomaly_count", sum(1 for n in parsed_nodes if n.anomalies.has_any))
    )
    return InspectResponse(
        engine=str(data.get("engine") or ""),
        build_id=build_id,
        build_id_hex=build_id_hex,
        codemap_status=str(data.get("codemap_status") or "none"),
        codemap_error=data.get("codemap_error"),
        symbolized=bool(data.get("symbolized", False)),
        anomaly_count=anomaly_count,
        frame_seq=int(data.get("frame_seq", 0)),
        viewport_width=float(data.get("viewport_width", 0.0)),
        viewport_height=float(data.get("viewport_height", 0.0)),
        nodes=parsed_nodes,
    )


def _normalize_build_id_hex(raw: Any) -> str:
    if isinstance(raw, int):
        return f"{raw:016x}"
    text = str(raw or "").strip().lower()
    if text.startswith("0x"):
        text = text[2:]
    return text.zfill(16) if text else ""


def symbolize_inspect_response(
    inspect: InspectResponse,
    codemap: dict[str, Any] | Path | str,
    *,
    strict: bool = False,
) -> InspectResponse:
    """Symbolizes a raw `StateApi.inspect` response offline using a sidecar `.draki-codemap.json`.

    Verifies `buildId` against `inspect.build_id_hex` before joining nodes by `uid`.
    On mismatch, raises `DevToolsCodeMapMismatchError` when `strict=True`, or returns a
    safe unsymbolized response with `codemap_status="build_id_mismatch"`.
    """
    if isinstance(codemap, (str, Path)):
        raw_text = Path(codemap).read_text(encoding="utf-8")
        cm_data = json.loads(raw_text)
    else:
        cm_data = codemap

    if not isinstance(cm_data, dict):
        msg = "CodeMap JSON root must be an object"
        if strict:
            raise DevToolsCodeMapError(msg)
        return InspectResponse(
            engine=inspect.engine,
            build_id=inspect.build_id,
            build_id_hex=inspect.build_id_hex,
            codemap_status="error",
            codemap_error=msg,
            symbolized=False,
            anomaly_count=inspect.anomaly_count,
            frame_seq=inspect.frame_seq,
            viewport_width=inspect.viewport_width,
            viewport_height=inspect.viewport_height,
            nodes=list(inspect.nodes),
        )

    cm_build_hex = _normalize_build_id_hex(cm_data.get("buildId"))
    expected_hex = _normalize_build_id_hex(inspect.build_id_hex)
    if expected_hex and inspect.build_id != 0 and cm_build_hex != expected_hex:
        actual = cm_build_hex or "missing"
        msg = (
            f"CodeMap build_id mismatch: binary expects 0x{expected_hex}, "
            f"sidecar has 0x{actual}"
        )
        if strict:
            raise DevToolsCodeMapMismatchError(msg)
        return InspectResponse(
            engine=inspect.engine,
            build_id=inspect.build_id,
            build_id_hex=inspect.build_id_hex,
            codemap_status="build_id_mismatch",
            codemap_error=msg,
            symbolized=False,
            anomaly_count=inspect.anomaly_count,
            frame_seq=inspect.frame_seq,
            viewport_width=inspect.viewport_width,
            viewport_height=inspect.viewport_height,
            nodes=list(inspect.nodes),
        )

    by_uid: dict[int, dict[str, Any]] = {}
    for entry in cm_data.get("nodes", []):
        if isinstance(entry, dict) and entry.get("uid") is not None:
            by_uid[int(entry["uid"])] = entry

    enriched: list[InspectNode] = []
    for node in inspect.nodes:
        meta = by_uid.get(node.uid)
        if meta is None:
            enriched.append(node)
            continue
        src = _parse_source_location(meta.get("source")) or node.source
        stack = (
            tuple(str(s) for s in meta["componentStack"])
            if isinstance(meta.get("componentStack"), list)
            else node.component_stack
        )
        meta_props = meta.get("props")
        base_id = str(meta.get("id") or "")
        loop_key = (node.loop_key or "").strip()
        if base_id:
            resolved_node_id = f"{base_id}[{loop_key}]" if loop_key else base_id
        else:
            resolved_node_id = node.node_id
        enriched.append(
            InspectNode(
                index=node.index,
                uid=node.uid,
                loop_key=node.loop_key,
                parent_idx=node.parent_idx,
                children=list(node.children),
                depth=node.depth,
                node_id=resolved_node_id,
                test_id=node.test_id if node.test_id is not None else meta.get("testId"),
                scope=str(meta["scope"]) if meta.get("scope") else node.scope,
                tag=str(meta["tag"]) if meta.get("tag") is not None else node.tag,
                text=node.text,
                window_label=node.window_label,
                x=node.x,
                y=node.y,
                width=node.width,
                height=node.height,
                clip_children=bool(node.clip_children or meta.get("clipChildren", False)),
                source=src,
                component_stack=stack,
                class_name=meta.get("className") if meta.get("className") is not None else node.class_name,
                props={str(k): str(v) for k, v in meta_props.items()}
                if isinstance(meta_props, dict)
                else node.props,
                anomalies=node.anomalies,
            )
        )

    return InspectResponse(
        engine=inspect.engine or str(cm_data.get("engine") or ""),
        build_id=inspect.build_id,
        build_id_hex=inspect.build_id_hex,
        codemap_status="loaded",
        codemap_error=None,
        symbolized=True,
        anomaly_count=inspect.anomaly_count,
        frame_seq=inspect.frame_seq,
        viewport_width=inspect.viewport_width,
        viewport_height=inspect.viewport_height,
        nodes=enriched,
    )


def parse_live_windows_response(data: dict[str, Any]) -> LiveWindowsResponse:
    windows = [
        LiveWindowInfo(
            label=str(item["label"]),
            title=str(item.get("title", "")),
            route=str(item.get("route", "")),
            visible=bool(item.get("visible", True)),
            focused=bool(item.get("focused", False)),
            viewport_width=float(item.get("viewport_width", 0.0)),
            viewport_height=float(item.get("viewport_height", 0.0)),
            frame_seq=int(item.get("frame_seq", 0)),
            page_state_debug=str(item.get("page_state_debug", "")),
        )
        for item in data.get("windows", [])
    ]
    focused_raw = data.get("focused_window")
    return LiveWindowsResponse(
        focused_window=str(focused_raw) if focused_raw is not None else None,
        windows=windows,
    )


def _peek_named_pipe_available(fd: int) -> int:
    """Return bytes ready to read on a Windows named-pipe fd via `kernel32.PeekNamedPipe`."""
    import ctypes
    import msvcrt
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.PeekNamedPipe.argtypes = [
        wintypes.HANDLE,
        wintypes.LPVOID,
        wintypes.DWORD,
        wintypes.LPDWORD,
        wintypes.LPDWORD,
        wintypes.LPDWORD,
    ]
    kernel32.PeekNamedPipe.restype = wintypes.BOOL
    handle = wintypes.HANDLE(msvcrt.get_osfhandle(fd))
    available = wintypes.DWORD(0)
    if not kernel32.PeekNamedPipe(handle, None, 0, None, ctypes.byref(available), None):
        raise ctypes.WinError(ctypes.get_last_error())
    return int(available.value)


def normalize_windows_pipe_name(raw: str) -> str:
    """Normalize an `ipc://` target into a Windows named pipe path (`\\\\.\\pipe\\...`)."""
    trimmed = raw.strip()
    prefix = "\\\\.\\pipe\\"
    if trimmed.lower().startswith(prefix):
        suffix = trimmed[len(prefix) :].strip("\\/")
        if not suffix:
            raise ValueError("empty windows named pipe name")
        return f"{prefix}{suffix}"
    cleaned = trimmed.strip("\\/")
    if not cleaned:
        raise ValueError("empty windows named pipe name")
    sanitized = "".join("-" if ch in ("\\", "/", ":") else ch for ch in cleaned)
    return f"{prefix}{sanitized}"


class BaseDevToolsClient(ABC):
    """Unified DevTools protocol contract shared identically by Iced and GPUI drivers."""

    @abstractmethod
    def close(self) -> None: ...

    @abstractmethod
    def health(self) -> dict[str, Any]: ...

    @abstractmethod
    def snapshot(self) -> dict[str, Any]: ...

    @abstractmethod
    def nodes(self, *, window_label: str | None = None) -> LiveNodesResponse: ...

    @abstractmethod
    def diagnostics(self) -> dict[str, Any]: ...

    @abstractmethod
    def inspect(
        self,
        *,
        window_label: str | None = None,
        strict: bool = False,
    ) -> InspectResponse: ...

    @abstractmethod
    def windows(self) -> LiveWindowsResponse: ...

    @abstractmethod
    def screenshot(
        self,
        *,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> bytes: ...

    @abstractmethod
    def command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]: ...

    @abstractmethod
    def trace(self) -> dict[str, Any]: ...

    # ---- Typed high-level cross-backend command helpers ----

    def router_push(self, url: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "router_push", "url": url}, await_frame=await_frame)

    def router_replace(self, url: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "router_replace", "url": url}, await_frame=await_frame)

    def router_back(self, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "router_back"}, await_frame=await_frame)

    def router_forward(self, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "router_forward"}, await_frame=await_frame)

    def router_jump(self, index: int, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "router_jump", "index": index}, await_frame=await_frame)

    def theme_set(self, mode: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "theme_set", "mode": mode}, await_frame=await_frame)

    def set_style_override(
        self,
        node_id: str,
        patch: dict[str, Any],
        *,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        return self.command(
            {"type": "set_style_override", "node_id": node_id, "patch": patch},
            await_frame=await_frame,
        )

    def clear_style_override(
        self,
        node_id: str | None = None,
        *,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "clear_style_override"}
        if node_id is not None:
            payload["node_id"] = node_id
        return self.command(payload, await_frame=await_frame)

    def select_element(
        self,
        node_id: str | None = None,
        *,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        return self.command({"type": "select_element", "node_id": node_id}, await_frame=await_frame)

    def hover_element(
        self,
        node_id: str | None = None,
        *,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        return self.command({"type": "hover_element", "node_id": node_id}, await_frame=await_frame)

    def toggle_layout_explain(
        self,
        enabled: bool,
        *,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        return self.command(
            {"type": "toggle_layout_explain", "enabled": enabled},
            await_frame=await_frame,
        )

    def clear_logs(self) -> dict[str, Any]:
        return self.command({"type": "clear_logs"})

    def anim_set_paused(self, paused: bool) -> dict[str, Any]:
        return self.command({"type": "anim_set_paused", "paused": paused})

    def anim_set_time_scale(self, scale: float) -> dict[str, Any]:
        return self.command({"type": "anim_set_time_scale", "scale": scale})

    def anim_set_scrub(self, secs: float | None = None) -> dict[str, Any]:
        return self.command({"type": "anim_set_scrub", "secs": secs})

    def anim_replay(self) -> dict[str, Any]:
        return self.command({"type": "anim_replay"})

    def anim_reset(self) -> dict[str, Any]:
        return self.command({"type": "anim_reset"})

    def chart_set_override(self, chart_id: str, patch: dict[str, Any]) -> dict[str, Any]:
        return self.command(
            {"type": "chart_set_override", "chart_id": chart_id, "patch": patch},
            await_frame=True,
        )

    def chart_clear_override(self, chart_id: str | None = None) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "chart_clear_override"}
        if chart_id is not None:
            payload["chart_id"] = chart_id
        return self.command(payload, await_frame=True)

    def record_start(
        self,
        *,
        fps: int | None = None,
        show_overlay: bool | None = None,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "record_start"}
        if fps is not None:
            payload["fps"] = fps
        if show_overlay is not None:
            payload["show_overlay"] = show_overlay
        return self.command(payload)

    def record_stop(self) -> dict[str, Any]:
        return self.command({"type": "record_stop"})

    def record_clear(self) -> dict[str, Any]:
        return self.command({"type": "record_clear"})

    def record_toggle_overlay(self, enabled: bool) -> dict[str, Any]:
        return self.command({"type": "record_toggle_overlay", "enabled": enabled})

    def inject_input(
        self,
        event: dict[str, Any],
        *,
        window_label: str | None = None,
        test_id: str | None = None,
        await_frame: bool = False,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "inject_input", "event": event}
        if window_label is not None:
            payload["window_label"] = window_label
        if test_id is not None:
            payload["test_id"] = test_id
        return self.command(payload, await_frame=await_frame)

    def focus_window(self, label: str, *, await_frame: bool = True) -> dict[str, Any]:
        return self.command({"type": "focus_window", "label": label}, await_frame=await_frame)

    def close_window(self, label: str, *, await_frame: bool = False) -> dict[str, Any]:
        return self.command({"type": "close_window", "label": label}, await_frame=await_frame)

    def focus_input(
        self,
        input_id: str,
        *,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "focus_input", "id": input_id}
        if window_label is not None:
            payload["window_label"] = window_label
        return self.command(payload, await_frame=await_frame)

    def click_node(
        self,
        test_id: str,
        *,
        button: str | None = None,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"type": "click_node", "test_id": test_id}
        if button is not None:
            payload["button"] = button
        if window_label is not None:
            payload["window_label"] = window_label
        return self.command(payload, await_frame=await_frame)

    def type_into(
        self,
        test_id: str,
        text: str,
        *,
        clear: bool = True,
        window_label: str | None = None,
        await_frame: bool = True,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "type": "type_into",
            "test_id": test_id,
            "text": text,
            "clear": clear,
        }
        if window_label is not None:
            payload["window_label"] = window_label
        return self.command(payload, await_frame=await_frame)


class DevToolsClient(BaseDevToolsClient):
    """NDJSON JSON-RPC 2.0 client over local IPC (`ipc://`) or TCP (`tcp://`)."""

    def __init__(self, endpoint: str, *, timeout: float = 5.0) -> None:
        self.endpoint = endpoint.strip()
        self.timeout = timeout
        self._lock = threading.Lock()
        self._next_id = 1
        self._sock: socket.socket | None = None
        self._pipe_fd: int | None = None
        self._rx_buf = bytearray()

    def close(self) -> None:
        with self._lock:
            self._reset_transport()

    def _reset_transport(self) -> None:
        if self._sock is not None:
            try:
                self._sock.close()
            except OSError:
                pass
            self._sock = None
        if self._pipe_fd is not None:
            try:
                os.close(self._pipe_fd)
            except OSError:
                pass
            self._pipe_fd = None
        self._rx_buf.clear()

    def _ensure_connected(self, timeout: float) -> None:
        if self._sock is not None or self._pipe_fd is not None:
            if self._sock is not None:
                self._sock.settimeout(timeout)
            return

        if self.endpoint.startswith("ipc://"):
            target = self.endpoint[len("ipc://") :]
            if sys.platform == "win32":
                pipe_name = normalize_windows_pipe_name(target)
                deadline = time.monotonic() + timeout
                while True:
                    try:
                        self._pipe_fd = os.open(pipe_name, os.O_RDWR | os.O_BINARY)
                        return
                    except OSError:
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(0.01)
            else:
                sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                sock.settimeout(timeout)
                try:
                    sock.connect(target)
                except OSError:
                    sock.close()
                    raise
                self._sock = sock
                return

        if self.endpoint.startswith("tcp://"):
            addr = self.endpoint[len("tcp://") :]
            host, sep, port_str = addr.rpartition(":")
            if not sep:
                raise DevToolsError(f"Invalid TCP DevTools endpoint: {self.endpoint!r}")
            host = host.strip("[]") or "127.0.0.1"
            sock = socket.create_connection((host, int(port_str)), timeout=timeout)
            sock.settimeout(timeout)
            self._sock = sock
            return

        raise DevToolsError(f"Unsupported DevTools endpoint scheme: {self.endpoint!r}")

    def _send_all(self, data: bytes) -> None:
        if self._sock is not None:
            self._sock.sendall(data)
            return
        if self._pipe_fd is not None:
            view = memoryview(data)
            sent = 0
            while sent < len(data):
                written = os.write(self._pipe_fd, view[sent:])
                if written <= 0:
                    raise DevToolsError("Short write to Windows named pipe")
                sent += written
            return
        raise DevToolsError("DevTools transport is not connected")

    def _read_pipe_chunk(self, deadline: float) -> bytes:
        """Read available bytes from the Windows named pipe without blocking past `deadline`."""
        assert self._pipe_fd is not None
        if sys.platform != "win32":
            return os.read(self._pipe_fd, 65536)
        while True:
            try:
                available = _peek_named_pipe_available(self._pipe_fd)
            except OSError as err:
                raise EOFError(f"DevTools named pipe closed: {err}") from err
            if available > 0:
                return os.read(self._pipe_fd, min(available, 65536))
            if time.monotonic() >= deadline:
                raise TimeoutError(
                    f"Timed out waiting for DevTools named pipe response on {self.endpoint}"
                )
            time.sleep(0.005)

    def _read_line(self, timeout: float | None = None) -> bytes:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        while True:
            nl = self._rx_buf.find(b"\n")
            if nl != -1:
                line = bytes(self._rx_buf[:nl])
                del self._rx_buf[: nl + 1]
                return line
            if self._sock is not None:
                chunk = self._sock.recv(65536)
            elif self._pipe_fd is not None:
                chunk = self._read_pipe_chunk(deadline)
            else:
                raise DevToolsError("DevTools transport is not connected")
            if not chunk:
                raise EOFError("DevTools IPC peer closed connection")
            self._rx_buf.extend(chunk)

    def rpc(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        *,
        timeout: float | None = None,
    ) -> Any:
        eff_timeout = self.timeout if timeout is None else timeout
        with self._lock:
            req_id = self._next_id
            self._next_id += 1
            frame = (
                json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "method": method,
                        "params": params or {},
                    },
                    separators=(",", ":"),
                ).encode("utf-8")
                + b"\n"
            )
            last_err: Exception | None = None
            for attempt in range(2):
                try:
                    self._ensure_connected(eff_timeout)
                    self._send_all(frame)
                    raw_line = self._read_line(eff_timeout)
                    break
                except (OSError, EOFError) as err:
                    self._reset_transport()
                    last_err = err
                    if attempt == 1:
                        raise DevToolsError(
                            f"DevTools RPC `{method}` transport error on {self.endpoint}: {err}"
                        ) from err
            else:
                raise DevToolsError(f"DevTools RPC `{method}` failed: {last_err}")

        try:
            resp = json.loads(raw_line.decode("utf-8"))
        except Exception as err:
            raise DevToolsError(f"Invalid JSON-RPC response for `{method}`: {err}") from err

        if not isinstance(resp, dict):
            raise DevToolsError(f"Malformed JSON-RPC response for `{method}`: {resp!r}")

        if "error" in resp and resp["error"] is not None:
            err_obj = resp["error"]
            code = int(err_obj.get("code", -32603))
            message = str(err_obj.get("message", "unknown rpc error"))
            if code == ERR_WINDOW_NOT_FOUND:
                raise DevToolsWindowNotFoundError(message)
            if code == ERR_CODEMAP_MISMATCH:
                raise DevToolsCodeMapMismatchError(message)
            if code == ERR_CODEMAP_ERROR:
                raise DevToolsCodeMapError(message)
            raise DevToolsError(f"DevTools RPC `{method}` error ({code}): {message}")

        result = resp.get("result")
        if isinstance(result, dict) and "return" in result:
            return result["return"]
        return result

    def health(self) -> dict[str, Any]:
        return dict(self.rpc("StateApi.health"))

    def snapshot(self) -> dict[str, Any]:
        return dict(self.rpc("StateApi.snapshot"))

    def nodes(self, *, window_label: str | None = None) -> LiveNodesResponse:
        params: dict[str, Any] = {}
        if window_label is not None:
            params["window_label"] = window_label
        return parse_live_nodes_response(self.rpc("StateApi.nodes", params))

    def diagnostics(self) -> dict[str, Any]:
        return dict(self.rpc("StateApi.diagnostics"))

    def inspect(
        self,
        *,
        window_label: str | None = None,
        strict: bool = False,
    ) -> InspectResponse:
        params: dict[str, Any] = {}
        if window_label is not None:
            params["window_label"] = window_label
        if strict:
            params["strict"] = True
        return parse_inspect_response(self.rpc("StateApi.inspect", params))

    def windows(self) -> LiveWindowsResponse:
        return parse_live_windows_response(self.rpc("StateApi.windows"))

    def screenshot(
        self,
        *,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> bytes:
        params: dict[str, Any] = {"inline_base64": True}
        if window_label is not None:
            params["window_label"] = window_label
        res = self.rpc(
            "StateApi.screenshot",
            params,
            timeout=timeout or max(self.timeout, 10.0),
        )
        if not isinstance(res, dict):
            raise DevToolsError(f"Unexpected screenshot RPC result: {res!r}")
        if res.get("png_base64"):
            return base64.b64decode(res["png_base64"])
        if res.get("path"):
            return Path(str(res["path"])).read_bytes()
        raise DevToolsError(f"Screenshot RPC returned neither png_base64 nor path: {res!r}")

    def command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]:
        cmd_type = payload.get("type")
        if not isinstance(cmd_type, str) or not cmd_type:
            raise DevToolsError(f"Missing command type in payload: {payload!r}")
        params = {k: v for k, v in payload.items() if k not in ("type", "await_frame", "timeout_ms")}
        eff_await = bool(await_frame or payload.get("await_frame", False))
        eff_timeout_ms = timeout_ms if timeout_ms is not None else payload.get("timeout_ms")
        if eff_await or eff_timeout_ms is not None:
            sync: dict[str, Any] = {"await_frame": eff_await}
            if eff_timeout_ms is not None:
                sync["timeout_ms"] = int(eff_timeout_ms)
            params["sync"] = sync
        req_timeout = max(self.timeout, ((int(eff_timeout_ms) if eff_timeout_ms else 2000) / 1000.0) + 3.0)
        return dict(self.rpc(f"ControlApi.{cmd_type}", params, timeout=req_timeout))

    def trace(self) -> dict[str, Any]:
        return dict(self.rpc("StateApi.trace", timeout=max(self.timeout, 15.0)))

    def export_recording(
        self,
        *,
        fmt: str,
        path: Path,
        draw_cursor: bool = True,
        timeout: float = 60.0,
    ) -> dict[str, Any]:
        return dict(
            self.rpc(
                "ControlApi.record_export",
                {
                    "format": fmt,
                    "path": str(path),
                    "draw_cursor": draw_cursor,
                },
                timeout=timeout,
            )
        )

