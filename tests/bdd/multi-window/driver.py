"""Real X11 + HTTP telemetry driver for the multi-window plugin BDD test suite."""

from __future__ import annotations

import json
import os
import re
import signal
import socket
import subprocess
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any

_ACTIVE_DRIVERS: list[MultiWindowDriver] = []

WINDOW_TITLE_PREFIX = "Draki MultiWindow"

# Deterministic click centers (relative to primary 760x540 window content area).
# Layout: padding=16, heading ~28px + gap=10 -> row 1 y=[54..96], row 2 y=[106..148], row 3 y=[158..200].
# Columns: width=220, gap=10 -> col 1 x=[16..236], col 2 x=[246..466], col 3 x=[476..696].
PRIMARY_BUTTON_COORDS: dict[str, tuple[int, int]] = {
    "Open Inspector": (126, 75),
    "Open Notes": (356, 75),
    "Close All Secondary": (586, 75),
    "Inspector -> Settings": (126, 127),
    "Rename Inspector": (356, 127),
    "Close Notes": (586, 127),
    "Refresh Window State": (126, 179),
    "Broadcast Sync": (356, 179),
    "Toggle Theme": (586, 179),
}

# Secondary window internal close button centers (relative to secondary content area).
SECONDARY_CLOSE_COORDS: dict[str, tuple[int, int]] = {
    "Draki MultiWindow · Notes": (140, 175),
    "Draki MultiWindow · Inspector": (195, 175),
}


def cleanup_active_drivers() -> None:
    for drv in list(_ACTIVE_DRIVERS):
        try:
            drv.stop()
        except Exception:
            pass
    _ACTIVE_DRIVERS.clear()


def _allocate_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def _extract_int(text: str, pattern: str) -> int | None:
    match = re.search(pattern, text)
    return int(match.group(1)) if match else None


def _default_binary_path(engine: str) -> Path:
    repo_root = Path(__file__).resolve().parents[3]
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(repo_root / "target")))
    pkg = "multi-window-iced" if engine == "iced" else "multi-window-gpui"
    return target_dir / "debug" / pkg


@dataclass(frozen=True)
class X11Window:
    wid: str
    title: str
    x: int
    y: int
    width: int
    height: int


class MultiWindowDriver:
    """Drives a compiled native multi-window Draki binary via real X11 + HTTP telemetry."""

    def __init__(self, *, engine: str, log_path: Path | None = None) -> None:
        self.engine = engine
        self.binary_path = _default_binary_path(engine)
        self.log_path = log_path
        self.display = os.environ.get("DISPLAY", ":99")
        self.port = 0
        self._proc: subprocess.Popen[bytes] | None = None
        self._log_file: Any = None

    def _x11_env(self) -> dict[str, str]:
        env = dict(os.environ)
        env["DISPLAY"] = self.display
        return env

    def _xrun(self, args: list[str], *, check: bool = True) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            args,
            env=self._x11_env(),
            capture_output=True,
            text=True,
            check=check,
            timeout=10.0,
        )

    def launch(self, *, policy: str = "primary", initial: str = "", timeout: float = 20.0) -> None:
        if not self.binary_path.is_file():
            raise FileNotFoundError(f"Multi-window binary not found: {self.binary_path}")

        self.port = _allocate_free_port()
        env = dict(os.environ)
        env["DISPLAY"] = self.display
        env["DRAKI_BDD_TELEMETRY_PORT"] = str(self.port)
        env["DRAKI_MULTI_WINDOW_POLICY"] = policy
        if initial:
            env["DRAKI_MULTI_WINDOW_INITIAL"] = initial
        else:
            env.pop("DRAKI_MULTI_WINDOW_INITIAL", None)
        if self.engine == "iced" and "ICED_BACKEND" not in env:
            env["ICED_BACKEND"] = os.environ.get("DRAKI_BDD_ICED_BACKEND", "tiny-skia")

        if self.log_path is not None:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self._log_file = self.log_path.open("wb")
            out_target = self._log_file
        else:
            out_target = subprocess.DEVNULL

        self._proc = subprocess.Popen(
            [str(self.binary_path)],
            env=env,
            stdout=out_target,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        _ACTIVE_DRIVERS.append(self)

        deadline = time.monotonic() + timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            self._ensure_alive()
            try:
                data = self.http_get("/health")
                if data.get("ok") is True:
                    break
            except (urllib.error.URLError, OSError, TimeoutError, json.JSONDecodeError) as err:
                last_err = err
            time.sleep(0.1)
        else:
            raise AssertionError(f"Telemetry server did not start within {timeout}s: {last_err}")

        self.wait_for_window_count(1, timeout=timeout, at_least=True)
        self.wait_for_window_ready("main", timeout=timeout)

    def _ensure_alive(self) -> None:
        if self._proc is not None and self._proc.poll() is not None:
            raise AssertionError(
                f"App exited prematurely with code {self._proc.returncode}.\n{self.read_logs()[-1500:]}"
            )

    def is_running(self) -> bool:
        return self._proc is not None and self._proc.poll() is None

    def wait_for_exit(self, *, timeout: float = 10.0) -> int:
        assert self._proc is not None
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            code = self._proc.poll()
            if code is not None:
                return code
            time.sleep(0.1)
        raise AssertionError(
            f"Process did not exit within {timeout:.1f}s. Open windows: {self.list_x11_windows()}"
        )

    def http_get(self, path: str) -> dict[str, Any]:
        with urllib.request.urlopen(f"http://127.0.0.1:{self.port}{path}", timeout=3.0) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def http_post(self, path: str, payload: dict[str, Any]) -> dict[str, Any]:
        body = json.dumps(payload).encode("utf-8")
        req = urllib.request.Request(
            f"http://127.0.0.1:{self.port}{path}",
            data=body,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=3.0) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def state(self) -> dict[str, Any]:
        self._ensure_alive()
        return self.http_get("/state")

    def list_x11_windows(self) -> list[X11Window]:
        wids: list[str] = []
        seen: set[str] = set()
        queries: list[list[str]] = [
            ["xdotool", "search", "--onlyvisible", "--name", WINDOW_TITLE_PREFIX],
        ]
        if self._proc is not None:
            queries.insert(
                0,
                ["xdotool", "search", "--onlyvisible", "--pid", str(self._proc.pid)],
            )
        for query in queries:
            res = self._xrun(query, check=False)
            if res.returncode == 0:
                for line in res.stdout.splitlines():
                    wid = line.strip()
                    if wid and wid not in seen:
                        seen.add(wid)
                        wids.append(wid)

        windows: list[X11Window] = []
        expected_pid = self._proc.pid if self._proc is not None else None
        for wid in wids:
            if expected_pid is not None:
                pid_res = self._xrun(["xdotool", "getwindowpid", wid], check=False)
                if pid_res.returncode == 0 and pid_res.stdout.strip().isdigit():
                    if int(pid_res.stdout.strip()) != expected_pid:
                        continue
            info = self._xrun(["xwininfo", "-id", wid], check=False)
            if info.returncode != 0:
                continue
            out = info.stdout
            if "Map State: IsViewable" not in out:
                continue
            x = _extract_int(out, r"Absolute upper-left X:\s*(-?\d+)")
            y = _extract_int(out, r"Absolute upper-left Y:\s*(-?\d+)")
            width = _extract_int(out, r"Width:\s*(\d+)")
            height = _extract_int(out, r"Height:\s*(\d+)")
            if None in (x, y, width, height) or width < 150 or height < 100:
                continue
            name_res = self._xrun(["xdotool", "getwindowname", wid], check=False)
            title = name_res.stdout.strip() if name_res.returncode == 0 else ""
            if WINDOW_TITLE_PREFIX not in title:
                continue
            windows.append(
                X11Window(wid=wid, title=title, x=x, y=y, width=width, height=height)
            )
        return windows

    def wait_for_window_count(
        self, expected: int, *, timeout: float = 12.0, at_least: bool = False
    ) -> list[X11Window]:
        deadline = time.monotonic() + timeout
        last: list[X11Window] = []
        while time.monotonic() < deadline:
            self._ensure_alive()
            last = self.list_x11_windows()
            if (len(last) >= expected) if at_least else (len(last) == expected):
                return last
            time.sleep(0.1)
        op = ">=" if at_least else "=="
        raise AssertionError(
            f"Expected visible X11 app windows {op} {expected} within {timeout:.1f}s, "
            f"got {len(last)}: {last}"
        )

    def wait_for_window_title(self, title: str, *, timeout: float = 12.0) -> X11Window:
        deadline = time.monotonic() + timeout
        last: list[X11Window] = []
        while time.monotonic() < deadline:
            self._ensure_alive()
            last = self.list_x11_windows()
            for win in last:
                if win.title == title:
                    return win
            time.sleep(0.1)
        raise AssertionError(
            f"Expected X11 window titled {title!r} within {timeout:.1f}s, visible: {last}"
        )

    def wait_for_window_ready(self, label: str, *, timeout: float = 12.0) -> None:
        deadline = time.monotonic() + timeout
        last_state: dict[str, Any] = {}
        while time.monotonic() < deadline:
            last_state = self.state()
            for w in last_state.get("windows", []):
                if w.get("label") == label and w.get("ready") is True:
                    return
            time.sleep(0.1)
        raise AssertionError(
            f"Expected window {label!r} to report ready=True within {timeout:.1f}s: {last_state}"
        )

    def focus_window(self, win: X11Window) -> None:
        self._xrun(["xdotool", "windowactivate", win.wid], check=False)
        self._xrun(["xdotool", "windowraise", win.wid], check=False)
        deadline = time.monotonic() + 1.5
        while time.monotonic() < deadline:
            active = self._xrun(["xdotool", "getactivewindow"], check=False)
            if active.returncode == 0 and active.stdout.strip() == win.wid:
                return
            time.sleep(0.04)

    def click_window_relative(self, title: str, rel_x: int, rel_y: int) -> None:
        win = self.wait_for_window_title(title)
        self.focus_window(win)
        win = self.wait_for_window_title(title)
        tx = win.x + rel_x
        ty = win.y + rel_y
        self._xrun(["xdotool", "mousemove", str(tx), str(ty)], check=True)
        time.sleep(0.05)
        self._xrun(["xdotool", "click", "1"], check=True)
        time.sleep(0.15)

    def close_x11_window(self, title: str) -> None:
        win = self.wait_for_window_title(title)
        self.focus_window(win)
        self._xrun(["xdotool", "key", "--clearmodifiers", "Alt+F4"], check=True)
        time.sleep(0.2)

    def read_logs(self) -> str:
        if self.log_path is None or not self.log_path.exists():
            return ""
        return self.log_path.read_text(encoding="utf-8", errors="replace")

    def stop(self) -> None:
        if self in _ACTIVE_DRIVERS:
            _ACTIVE_DRIVERS.remove(self)
        if self._proc is not None:
            if self._proc.poll() is None:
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
