"""Typed cross-backend DevTools protocol clients for Iced, GPUI (HTTP) and Web (WASM bridge)."""

from __future__ import annotations

import json
from abc import ABC, abstractmethod
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import requests

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


class DevToolsError(RuntimeError):
    """Base error raised when a DevTools endpoint or command fails."""


class DevToolsWindowNotFoundError(DevToolsError):
    """Raised when a requested window label does not exist (HTTP 404)."""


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

    def for_window(self, window_label: str | None) -> list[LiveNode]:
        if window_label is None:
            return list(self.nodes)
        return [n for n in self.nodes if n.window_label == window_label]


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
        )
        for item in data.get("nodes", [])
    ]
    return LiveNodesResponse(
        frame_seq=int(data.get("frame_seq", 0)),
        viewport_width=float(data.get("viewport_width", 0.0)),
        viewport_height=float(data.get("viewport_height", 0.0)),
        nodes=parsed,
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


class BaseDevToolsClient(ABC):
    """Unified DevTools protocol contract shared identically by Iced, GPUI, and Web drivers."""

    @abstractmethod
    def close(self) -> None: ...

    @abstractmethod
    def health(self) -> dict[str, Any]: ...

    @abstractmethod
    def snapshot(self) -> dict[str, Any]: ...

    @abstractmethod
    def nodes(self) -> LiveNodesResponse: ...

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
    """HTTP client talking to one running native Draki app's DevTools server (Iced / GPUI)."""

    def __init__(self, base_url: str, *, timeout: float = 5.0, token: str | None = None) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout
        self._session = requests.Session()
        if token:
            self._session.headers["Authorization"] = f"Bearer {token}"

    def close(self) -> None:
        self._session.close()

    def health(self) -> dict[str, Any]:
        resp = self._session.get(f"{self.base_url}/api/health", timeout=self.timeout)
        resp.raise_for_status()
        return resp.json()

    def snapshot(self) -> dict[str, Any]:
        resp = self._session.get(f"{self.base_url}/api/snapshot", timeout=self.timeout)
        resp.raise_for_status()
        return resp.json()

    def nodes(self) -> LiveNodesResponse:
        resp = self._session.get(f"{self.base_url}/api/nodes", timeout=self.timeout)
        resp.raise_for_status()
        return parse_live_nodes_response(resp.json())

    def windows(self) -> LiveWindowsResponse:
        resp = self._session.get(f"{self.base_url}/api/windows", timeout=self.timeout)
        resp.raise_for_status()
        return parse_live_windows_response(resp.json())

    def screenshot(
        self,
        *,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> bytes:
        params = {"window": window_label} if window_label else None
        resp = self._session.get(
            f"{self.base_url}/api/screenshot",
            params=params,
            timeout=timeout or max(self.timeout, 10.0),
        )
        if resp.status_code == 404:
            raise DevToolsWindowNotFoundError(
                f"DevTools screenshot returned 404 for window={window_label!r}: {resp.text}"
            )
        if resp.status_code >= 400:
            raise DevToolsError(
                f"DevTools screenshot failed ({resp.status_code}) for window={window_label!r}: {resp.text}"
            )
        return bytes(resp.content)

    def command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]:
        body = dict(payload)
        if await_frame:
            body["await_frame"] = True
        if timeout_ms is not None:
            body["timeout_ms"] = int(timeout_ms)
        req_timeout = max(self.timeout, ((timeout_ms or 2000) / 1000.0) + 3.0)
        resp = self._session.post(
            f"{self.base_url}/api/command",
            json=body,
            timeout=req_timeout,
        )
        resp.raise_for_status()
        return resp.json()

    def trace(self) -> dict[str, Any]:
        resp = self._session.get(f"{self.base_url}/api/trace", timeout=max(self.timeout, 15.0))
        resp.raise_for_status()
        return resp.json()

    def export_recording(
        self,
        *,
        fmt: str,
        path: Path,
        draw_cursor: bool = True,
        timeout: float = 60.0,
    ) -> dict[str, Any]:
        resp = self._session.post(
            f"{self.base_url}/api/trace/export",
            json={
                "format": fmt,
                "path": str(path),
                "draw_cursor": draw_cursor,
            },
            timeout=timeout,
        )
        resp.raise_for_status()
        return resp.json()


class WebDevToolsClient(BaseDevToolsClient):
    """Playwright-backed DevTools client talking to `window.__drakiDevTools` in Web WASM."""

    def __init__(self, get_page: Callable[[], Any]) -> None:
        self._get_page = get_page

    def close(self) -> None:
        return

    def _call_bridge(self, method: str, *args: Any) -> dict[str, Any]:
        page = self._get_page()
        raw = page.evaluate(
            """([fnName, fnArgs]) => {
                const bridge = window.__drakiDevTools;
                if (!bridge || typeof bridge[fnName] !== 'function') {
                    throw new Error(
                        `window.__drakiDevTools.${fnName} is unavailable (enable Web devtools)`
                    );
                }
                return bridge[fnName](...fnArgs);
            }""",
            [method, list(args)],
        )
        if isinstance(raw, str):
            return json.loads(raw)
        if isinstance(raw, dict):
            return raw
        raise DevToolsError(f"Unexpected __drakiDevTools.{method}() return type: {type(raw)!r}")

    def health(self) -> dict[str, Any]:
        return self._call_bridge("health")

    def snapshot(self) -> dict[str, Any]:
        return self._call_bridge("snapshot")

    def nodes(self) -> LiveNodesResponse:
        return parse_live_nodes_response(self._call_bridge("nodes"))

    def windows(self) -> LiveWindowsResponse:
        return parse_live_windows_response(self._call_bridge("windows"))

    def screenshot(
        self,
        *,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> bytes:
        del timeout
        if window_label is not None:
            wins = self.windows()
            if wins.get(window_label) is None:
                raise DevToolsWindowNotFoundError(
                    f"Web DevTools window {window_label!r} not found (open: {wins.labels})"
                )
        page = self._get_page()
        return bytes(page.screenshot(type="png"))

    def command(
        self,
        payload: dict[str, Any],
        *,
        await_frame: bool = False,
        timeout_ms: int | None = None,
    ) -> dict[str, Any]:
        del await_frame, timeout_ms
        # Strip transport-only wait flags before forwarding to the Rust DevToolsCommand serde bridge.
        clean = {k: v for k, v in payload.items() if k not in ("await_frame", "timeout_ms")}
        snap = self._call_bridge("command", json.dumps(clean))
        page = self._get_page()
        page.evaluate(
            """() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)))"""
        )
        return snap

    def trace(self) -> dict[str, Any]:
        return self._call_bridge("trace")
