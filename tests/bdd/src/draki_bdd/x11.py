"""X11 display interaction, clipboard, notification, and screenshot helpers."""

from __future__ import annotations

import os
import re
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

from . import config


@dataclass(frozen=True)
class WindowGeometry:
    wid: str
    x: int
    y: int
    width: int
    height: int


class X11Display:
    """Drives real X11 pointer/keyboard input and inspects Xvfb window geometry."""

    def __init__(self, display: str | None = None) -> None:
        self.display = display or os.environ.get("DISPLAY", ":99")

    def _env(self) -> dict[str, str]:
        env = dict(os.environ)
        env["DISPLAY"] = self.display
        return env

    def _run(
        self,
        args: list[str],
        *,
        check: bool = True,
        timeout: float = 10.0,
    ) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            args,
            env=self._env(),
            capture_output=True,
            text=True,
            check=check,
            timeout=timeout,
        )

    def find_window(self, *, pid: int | None = None, title_hint: str | None = None) -> WindowGeometry | None:
        candidates: list[str] = []
        if pid is not None:
            res = self._run(
                ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
                check=False,
            )
            if res.returncode == 0:
                candidates.extend(line.strip() for line in res.stdout.splitlines() if line.strip())
        if not candidates and title_hint:
            res = self._run(
                ["xdotool", "search", "--onlyvisible", "--name", title_hint],
                check=False,
            )
            if res.returncode == 0:
                candidates.extend(line.strip() for line in res.stdout.splitlines() if line.strip())
        if not candidates:
            res = self._run(
                ["xdotool", "search", "--onlyvisible", "--class", "."],
                check=False,
            )
            if res.returncode == 0:
                candidates.extend(line.strip() for line in res.stdout.splitlines() if line.strip())

        best: WindowGeometry | None = None
        for wid in reversed(candidates):
            geom = self.window_geometry(wid)
            if geom is not None and geom.width >= 200 and geom.height >= 150:
                best = geom
                break
        return best

    def window_geometry(self, wid: str) -> WindowGeometry | None:
        res = self._run(["xwininfo", "-id", wid], check=False)
        if res.returncode != 0:
            return None
        out = res.stdout
        abs_x = _extract_int(out, r"Absolute upper-left X:\s*(-?\d+)")
        abs_y = _extract_int(out, r"Absolute upper-left Y:\s*(-?\d+)")
        width = _extract_int(out, r"Width:\s*(\d+)")
        height = _extract_int(out, r"Height:\s*(\d+)")
        if None in (abs_x, abs_y, width, height):
            return None
        return WindowGeometry(
            wid=wid,
            x=abs_x,
            y=abs_y,
            width=width,
            height=height,
        )

    def wait_for_window(
        self,
        *,
        pid: int | None = None,
        title_hint: str | None = None,
        timeout: float = 15.0,
    ) -> WindowGeometry:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            geom = self.find_window(pid=pid, title_hint=title_hint)
            if geom is not None:
                self.focus_window(geom.wid)
                return geom
            time.sleep(0.1)
        raise AssertionError(
            f"No visible X11 window found within {timeout:.1f}s (pid={pid}, title={title_hint!r})"
        )

    def focus_window(self, wid: str) -> None:
        self._run(["xdotool", "windowactivate", "--sync", wid], check=False)
        self._run(["xdotool", "windowraise", wid], check=False)

    def mouse_location(self) -> tuple[int, int]:
        res = self._run(["xdotool", "getmouselocation", "--shell"], check=False)
        if res.returncode != 0:
            return (0, 0)
        x = _extract_int(res.stdout, r"X=(\d+)") or 0
        y = _extract_int(res.stdout, r"Y=(\d+)") or 0
        return (x, y)

    def smooth_move(
        self,
        target_x: float,
        target_y: float,
        *,
        steps: int = 8,
        duration: float = 0.08,
    ) -> None:
        sx, sy = self.mouse_location()
        tx, ty = int(round(target_x)), int(round(target_y))
        if abs(tx - sx) <= 2 and abs(ty - sy) <= 2:
            self._run(["xdotool", "mousemove", "--sync", str(tx), str(ty)], check=False)
            return
        step_sleep = duration / max(1, steps)
        for i in range(1, steps + 1):
            t = i / steps
            ix = int(round(sx + (tx - sx) * t))
            iy = int(round(sy + (ty - sy) * t))
            self._run(["xdotool", "mousemove", str(ix), str(iy)], check=False)
            time.sleep(step_sleep)
        self._run(["xdotool", "mousemove", "--sync", str(tx), str(ty)], check=False)

    def click(self, x: float, y: float, *, button: int = 1) -> None:
        self.smooth_move(x, y)
        time.sleep(0.03)
        self._run(["xdotool", "click", str(button)], check=True)

    def double_click(self, x: float, y: float) -> None:
        self.smooth_move(x, y)
        time.sleep(0.03)
        self._run(["xdotool", "click", "--repeat", "2", "--delay", "60", "1"], check=True)

    def drag(
        self,
        start_x: float,
        start_y: float,
        end_x: float,
        end_y: float,
        *,
        steps: int = 10,
    ) -> None:
        self.smooth_move(start_x, start_y)
        time.sleep(0.04)
        self._run(["xdotool", "mousedown", "1"], check=True)
        time.sleep(0.04)
        self.smooth_move(end_x, end_y, steps=steps, duration=0.14)
        time.sleep(0.04)
        self._run(["xdotool", "mouseup", "1"], check=True)

    def scroll(self, x: float, y: float, *, clicks: int) -> None:
        self.smooth_move(x, y)
        time.sleep(0.03)
        # X11 button 4 = scroll up, button 5 = scroll down.
        button = "5" if clicks > 0 else "4"
        repeat = str(abs(clicks))
        self._run(["xdotool", "click", "--repeat", repeat, "--delay", "30", button], check=True)

    def type_text(self, text: str, *, delay_ms: int = 20) -> None:
        for ch in text:
            self._run(
                ["xdotool", "type", "--clearmodifiers", "--delay", str(delay_ms), "--", ch],
                check=True,
            )
            time.sleep(0.01)

    def press_key(self, key_combo: str) -> None:
        self._run(["xdotool", "key", "--clearmodifiers", key_combo], check=True)

    def clipboard_read(self) -> str:
        res = self._run(["xclip", "-o", "-selection", "clipboard"], check=False, timeout=3.0)
        return res.stdout if res.returncode == 0 else ""

    def clipboard_write(self, text: str) -> None:
        # xclip forks to serve selection requests; close stdout/stderr so Popen does not hang.
        proc = subprocess.Popen(
            ["xclip", "-i", "-selection", "clipboard"],
            env=self._env(),
            stdin=subprocess.PIPE,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        assert proc.stdin is not None
        proc.stdin.write(text.encode("utf-8"))
        proc.stdin.close()
        proc.wait(timeout=3.0)

    def clear_notifications(self) -> None:
        if config.NOTIFICATIONS_LOG.exists():
            config.NOTIFICATIONS_LOG.unlink()

    def notifications(self) -> list[tuple[str, str]]:
        if not config.NOTIFICATIONS_LOG.exists():
            return []
        entries: list[tuple[str, str]] = []
        for line in config.NOTIFICATIONS_LOG.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            parts = line.split("\t", 1)
            entries.append((parts[0], parts[1] if len(parts) > 1 else ""))
        return entries

    def screenshot(self, path: Path, *, region: WindowGeometry | None = None) -> Path:
        path.parent.mkdir(parents=True, exist_ok=True)
        cmd = ["ffmpeg", "-y", "-loglevel", "error", "-f", "x11grab"]
        if region is not None:
            w = max(2, region.width)
            h = max(2, region.height)
            cmd += ["-video_size", f"{w}x{h}", "-i", f"{self.display}+{region.x},{region.y}"]
        else:
            cmd += ["-video_size", "1360x900", "-i", f"{self.display}+0,0"]
        cmd += ["-frames:v", "1", str(path)]
        self._run(cmd, check=True, timeout=15.0)
        return path


def _extract_int(text: str, pattern: str) -> int | None:
    match = re.search(pattern, text)
    if match is None:
        return None
    return int(match.group(1))
