"""Object-oriented Playwright Chromium driver and static HTTP server for Web WASM BDD tests."""

from __future__ import annotations

import atexit
import functools
import json
import math
import re
import shutil
import subprocess
import tempfile
import threading
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import requests

from .. import config
from ..devtools_client import WebDevToolsClient
from .base import BaseAppDriver, RecordingMetrics

_ACTIVE_WEB_SERVERS: list[WebStaticServer] = []
_ACTIVE_WEB_DRIVERS: list[WebShowcaseDriver] = []

_HEX_COLOR_RE = re.compile(r"^#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})$")
_PX_VALUE_RE = re.compile(r"^(-?\d+(?:\.\d+)?)px$")
_MATRIX_2D_RE = re.compile(r"^matrix\(\s*([^)]+)\s*\)$", re.IGNORECASE)
_MATRIX_3D_RE = re.compile(r"^matrix3d\(\s*([^)]+)\s*\)$", re.IGNORECASE)


def cleanup_registered_web_drivers() -> None:
    """Stop any lingering Playwright browsers, contexts, and ephemeral static HTTP servers."""
    for driver in list(_ACTIVE_WEB_DRIVERS):
        try:
            driver.stop()
        except Exception:
            pass
    _ACTIVE_WEB_DRIVERS.clear()

    for server in list(_ACTIVE_WEB_SERVERS):
        try:
            server.stop()
        except Exception:
            pass
    _ACTIVE_WEB_SERVERS.clear()


atexit.register(cleanup_registered_web_drivers)


def normalize_css_color(color: str) -> str:
    """Normalize CSS hex colors (e.g. '#0ea5e9') into Chromium's 'rgb(r, g, b)' format."""
    cleaned = color.strip().lower()
    match = _HEX_COLOR_RE.match(cleaned)
    if not match:
        return " ".join(cleaned.split())
    hex_digits = match.group(1)
    if len(hex_digits) == 3:
        hex_digits = "".join(ch * 2 for ch in hex_digits)
    r = int(hex_digits[0:2], 16)
    g = int(hex_digits[2:4], 16)
    b = int(hex_digits[4:6], 16)
    return f"rgb({r}, {g}, {b})"


def _parse_matrix_components(body: str, expected_len: int) -> list[float] | None:
    parts = [part.strip() for part in body.split(",")]
    if len(parts) != expected_len:
        return None
    values: list[float] = []
    for part in parts:
        try:
            num = float(part)
        except ValueError:
            return None
        if not math.isfinite(num):
            return None
        values.append(num)
    return values


def is_non_identity_css_transform(raw: str) -> bool:
    """Return True only when a computed CSS transform is a non-identity matrix or matrix3d."""
    cleaned = raw.strip()
    if not cleaned or cleaned.lower() == "none":
        return False

    match_2d = _MATRIX_2D_RE.match(cleaned)
    if match_2d:
        vals = _parse_matrix_components(match_2d.group(1), 6)
        if vals is None:
            return False
        a, b, c, d, tx, ty = vals
        is_identity = (
            abs(a - 1.0) < 1e-3
            and abs(b) < 1e-3
            and abs(c) < 1e-3
            and abs(d - 1.0) < 1e-3
            and abs(tx) < 0.5
            and abs(ty) < 0.5
        )
        return not is_identity

    match_3d = _MATRIX_3D_RE.match(cleaned)
    if match_3d:
        vals = _parse_matrix_components(match_3d.group(1), 16)
        if vals is None:
            return False
        diag_indices = (0, 5, 10, 15)
        trans_indices = (12, 13, 14)
        is_identity = (
            all(abs(vals[i] - 1.0) < 1e-3 for i in diag_indices)
            and all(abs(vals[i]) < 0.5 for i in trans_indices)
            and all(
                abs(vals[i]) < 1e-3
                for i in range(16)
                if i not in diag_indices and i not in trans_indices
            )
        )
        return not is_identity

    return False


def _build_static_handler(dist_dir: Path) -> type[SimpleHTTPRequestHandler]:
    class _DrakiWebStaticHandler(SimpleHTTPRequestHandler):
        extensions_map = {
            **SimpleHTTPRequestHandler.extensions_map,
            ".wasm": "application/wasm",
            ".js": "application/javascript",
            ".mjs": "application/javascript",
            ".html": "text/html; charset=utf-8",
            ".htm": "text/html; charset=utf-8",
            ".css": "text/css; charset=utf-8",
            ".json": "application/json",
            ".svg": "image/svg+xml",
        }

        def do_GET(self) -> None:  # noqa: N802
            if self.path.split("?", 1)[0] == "/favicon.ico":
                if not (dist_dir / "favicon.ico").is_file():
                    self.send_response(204)
                    self.end_headers()
                    return
            super().do_GET()

        def end_headers(self) -> None:
            self.send_header("Cache-Control", "no-store")
            super().end_headers()

        def log_message(self, format: str, *args: object) -> None:  # noqa: A002
            return

    return _DrakiWebStaticHandler


class _EphemeralHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True


class WebStaticServer:
    """Serves a compiled Web WASM dist directory on an ephemeral loopback port."""

    def __init__(self, dist_dir: Path, *, host: str = "127.0.0.1") -> None:
        self.dist_dir = dist_dir.resolve()
        self.host = host
        self.port: int = 0
        self._httpd: ThreadingHTTPServer | None = None
        self._thread: threading.Thread | None = None

    @property
    def base_url(self) -> str:
        if self.port <= 0:
            raise RuntimeError("WebStaticServer has not been started")
        return f"http://{self.host}:{self.port}"

    def url_for(self, path: str) -> str:
        normalized = path if path.startswith("/") else f"/{path}"
        return f"{self.base_url}{normalized}"

    def start(self, *, timeout: float = 10.0) -> str:
        if not self.dist_dir.is_dir():
            raise FileNotFoundError(
                f"Web showcase dist directory not found at {self.dist_dir}. "
                "Run `bash scripts/build-web-showcase.sh` first."
            )
        if not (self.dist_dir / "index.html").is_file():
            raise FileNotFoundError(
                f"Web showcase entrypoint missing: {self.dist_dir / 'index.html'}. "
                "Run `bash scripts/build-web-showcase.sh` first."
            )

        self.stop()
        handler_cls = _build_static_handler(self.dist_dir)
        handler = functools.partial(handler_cls, directory=str(self.dist_dir))
        self._httpd = _EphemeralHTTPServer((self.host, 0), handler)
        self.port = int(self._httpd.server_address[1])
        self._thread = threading.Thread(
            target=self._httpd.serve_forever,
            kwargs={"poll_interval": 0.1},
            name=f"draki-web-static-{self.port}",
            daemon=True,
        )
        self._thread.start()
        _ACTIVE_WEB_SERVERS.append(self)

        try:
            self.probe_path("/index.html", timeout=timeout)
        except Exception:
            self.stop()
            raise
        return self.base_url

    def probe_path(self, path: str, *, timeout: float = 10.0) -> None:
        url = self.url_for(path)
        deadline = time.monotonic() + timeout
        last_err: Exception | None = None
        while time.monotonic() < deadline:
            try:
                resp = requests.get(url, timeout=1.0)
                if resp.status_code == 200:
                    return
                last_err = RuntimeError(f"GET {url} returned HTTP {resp.status_code}")
            except Exception as err:
                last_err = err
            time.sleep(0.05)
        raise RuntimeError(f"WebStaticServer readiness probe failed for {url}: {last_err}")

    def stop(self) -> None:
        if self in _ACTIVE_WEB_SERVERS:
            _ACTIVE_WEB_SERVERS.remove(self)
        httpd = self._httpd
        thread = self._thread
        self._httpd = None
        self._thread = None
        self.port = 0
        if httpd is not None:
            try:
                httpd.shutdown()
            except Exception:
                pass
            try:
                httpd.server_close()
            except Exception:
                pass
        if thread is not None and thread.is_alive():
            thread.join(timeout=2.0)

    def __enter__(self) -> WebStaticServer:
        self.start()
        return self

    def __exit__(self, *_exc: object) -> None:
        self.stop()


class WebShowcaseDriver(BaseAppDriver):
    """Object-oriented Playwright Chromium driver for Draki Web WASM showcase scenarios."""

    def __init__(
        self,
        *,
        dist_dir: Path | None = None,
        log_path: Path | None = None,
        timeout: float = config.UI_TIMEOUT,
        viewport: tuple[int, int] = (1280, 900),
        headless: bool = True,
    ) -> None:
        self.engine = "web"
        self.dist_dir = (dist_dir or config.default_web_dist_dir()).resolve()
        self.log_path = log_path
        self.timeout = timeout
        self.viewport = viewport
        self.headless = headless

        self._server: WebStaticServer | None = None
        self._playwright: Any = None
        self._browser: Any = None
        self._context: Any = None
        self._page: Any = None
        self._devtools_client = WebDevToolsClient(self._require_page)
        self._video_tmp_dir: Path | None = None
        self._console_logs: list[str] = []
        self._browser_errors: list[str] = []
        self._captured_styles: dict[tuple[str, str], str] = {}
        self._captured_texts: dict[str, str] = {}
        self._click_count: int = 0
        self._event_count: int = 0
        self._started_at: float | None = None
        self._mode: str = "fresh"
        self._current_url: str = ""

    @property
    def is_running(self) -> bool:
        return self._page is not None and self._context is not None

    @property
    def devtools(self) -> WebDevToolsClient:
        return self._devtools_client

    def _require_page(self) -> Any:
        if self._page is None:
            raise RuntimeError("WebShowcaseDriver browser page is not active; call launch() first.")
        return self._page

    def _timeout_ms(self, timeout: float | None = None) -> int:
        return max(100, int((self.timeout if timeout is None else timeout) * 1000))

    def _testid_selector(self, test_id: str) -> str:
        return f"[data-testid={json.dumps(test_id)}]"

    def _by_testid(self, test_id: str) -> Any:
        return self._require_page().locator(self._testid_selector(test_id))

    def _keyed_row_locator(self, key: str) -> Any:
        page = self._require_page()
        k = json.dumps(key)
        return page.locator(f"[data-key={k}], [data-row-key={k}]")

    def _keyed_row_child_locator(self, key: str, test_id: str) -> Any:
        page = self._require_page()
        k = json.dumps(key)
        tid = json.dumps(test_id)
        return page.locator(
            f"[data-key={k}] [data-testid={tid}], "
            f"[data-key={k}][data-testid={tid}], "
            f"[data-row-key={k}] [data-testid={tid}], "
            f"[data-row-key={k}][data-testid={tid}]"
        )

    def _append_log(self, line: str, *, is_error: bool = False) -> None:
        self._console_logs.append(line)
        if is_error:
            self._browser_errors.append(line)
        if self.log_path is not None:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            with self.log_path.open("a", encoding="utf-8") as fh:
                fh.write(f"{line}\n")

    def _on_console(self, msg: Any) -> None:
        msg_type = getattr(msg, "type", "log")
        text = getattr(msg, "text", str(msg))
        self._append_log(f"[console.{msg_type}] {text}", is_error=(msg_type == "error"))

    def _on_page_error(self, err: Any) -> None:
        self._append_log(f"[pageerror] {err}", is_error=True)

    def _on_request_failed(self, req: Any) -> None:
        url = getattr(req, "url", "")
        if url.endswith("/favicon.ico"):
            return
        failure = getattr(req, "failure", None)
        self._append_log(f"[requestfailed] {url}: {failure}", is_error=True)

    def _wait_animation_frames(self, count: int = 2) -> None:
        page = self._require_page()
        page.evaluate(
            """(n) => new Promise((resolve) => {
                let remaining = Math.max(1, n);
                const step = () => {
                    remaining -= 1;
                    if (remaining <= 0) resolve();
                    else requestAnimationFrame(step);
                };
                requestAnimationFrame(step);
            })""",
            count,
        )

    def launch(self, mode: str = "fresh", *, timeout: float | None = None) -> None:
        """Start an isolated static server + Chromium context and wait for WASM readiness."""
        if mode not in ("fresh", "ssr"):
            raise ValueError(f"Unsupported Web showcase launch mode: {mode!r} (expected 'fresh' or 'ssr')")

        self.stop()
        self._mode = mode
        self._console_logs = []
        self._browser_errors = []
        self._captured_styles = {}
        self._captured_texts = {}
        self._click_count = 0
        self._event_count = 0
        if self.log_path is not None:
            self.log_path.parent.mkdir(parents=True, exist_ok=True)
            self.log_path.write_text("", encoding="utf-8")

        from playwright.sync_api import sync_playwright

        effective_timeout = self.timeout if timeout is None else timeout
        entry_path = "/index.html" if mode == "fresh" else "/ssr.html"

        self._server = WebStaticServer(self.dist_dir)
        self._server.start(timeout=effective_timeout)
        if entry_path != "/index.html":
            self._server.probe_path(entry_path, timeout=effective_timeout)

        self._video_tmp_dir = Path(tempfile.mkdtemp(prefix="draki-web-video-"))
        self._playwright = sync_playwright().start()
        _ACTIVE_WEB_DRIVERS.append(self)

        try:
            self._browser = self._playwright.chromium.launch(headless=self.headless)
            self._context = self._browser.new_context(
                viewport={"width": self.viewport[0], "height": self.viewport[1]},
                record_video_dir=str(self._video_tmp_dir),
                record_video_size={"width": self.viewport[0], "height": self.viewport[1]},
            )
            self._page = self._context.new_page()
            self._page.set_default_timeout(self._timeout_ms(effective_timeout))
            self._page.on("console", self._on_console)
            self._page.on("pageerror", self._on_page_error)
            self._page.on("requestfailed", self._on_request_failed)

            self._current_url = self._server.url_for(entry_path)
            self._page.goto(self._current_url, wait_until="domcontentloaded")
            self._page.wait_for_function(
                "() => window.__drakiWebReady === true",
                timeout=self._timeout_ms(effective_timeout),
            )
            self._wait_animation_frames(2)
            self._started_at = time.monotonic()
            self.assert_no_browser_errors()
        except Exception:
            self.stop()
            raise

    def click(self, test_id: str, *, nth: int = 0) -> None:
        locator = self._by_testid(test_id).nth(nth)
        locator.scroll_into_view_if_needed()
        locator.click()
        self._click_count += 1
        self._event_count += 1
        self._wait_animation_frames(2)

    def click_in_keyed_row(self, key: str, test_id: str) -> None:
        locator = self._keyed_row_child_locator(key, test_id).first
        locator.scroll_into_view_if_needed()
        locator.click()
        self._click_count += 1
        self._event_count += 1
        self._wait_animation_frames(2)

    def hover(self, test_id: str, *, nth: int = 0) -> None:
        locator = self._by_testid(test_id).nth(nth)
        locator.scroll_into_view_if_needed()
        locator.hover()
        self._event_count += 1
        self._wait_animation_frames(2)

    def unhover(self) -> None:
        page = self._require_page()
        page.mouse.move(1, 1)
        self._event_count += 1
        self._wait_animation_frames(2)

    def fill(self, test_id: str, text: str, *, clear: bool = True, nth: int = 0) -> None:
        locator = self._by_testid(test_id).nth(nth)
        locator.scroll_into_view_if_needed()
        widget = locator.get_attribute("data-widget")
        target = locator.locator('input[data-combobox-input="true"]').first if widget == "combobox" else locator
        if clear:
            target.fill(text)
        else:
            target.focus()
            target.type(text)
        self._event_count += 1
        self._wait_animation_frames(2)

    def search_and_select_combobox(self, test_id: str, query: str, option_value: str) -> None:
        root = self._by_testid(test_id).first
        root.scroll_into_view_if_needed()
        search_input = root.locator('input[data-combobox-input="true"]').first
        search_input.fill(query)
        self._event_count += 1
        self._wait_animation_frames(2)

        option = root.locator(f"button[data-combobox-option={json.dumps(option_value)}]").first
        option.wait_for(state="visible", timeout=self._timeout_ms())
        option.click()
        self._click_count += 1
        self._event_count += 1
        self._wait_animation_frames(2)

    def select_option(self, test_id: str, value: str) -> None:
        locator = self._by_testid(test_id).first
        locator.scroll_into_view_if_needed()
        widget = locator.get_attribute("data-widget")
        if widget == "combobox":
            self.search_and_select_combobox(test_id, value, value)
            return
        locator.select_option(value=value)
        self._event_count += 1
        self._wait_animation_frames(2)

    def set_slider(self, test_id: str, value: float | int) -> None:
        locator = self._by_testid(test_id).first
        locator.scroll_into_view_if_needed()
        val_str = str(int(value)) if float(value).is_integer() else str(value)
        locator.fill(val_str)
        self._event_count += 1
        self._wait_animation_frames(2)

    def drag_splitter(
        self,
        splitter_index: int,
        delta_px: float,
        *,
        pane_grid_test_id: str | None = None,
    ) -> None:
        page = self._require_page()
        idx_sel = f'[data-draki-splitter="true"][data-draki-splitter-index="{splitter_index}"]'
        if pane_grid_test_id:
            grid = self._by_testid(pane_grid_test_id).first
            splitter = grid.locator(idx_sel).first
            if splitter.count() == 0:
                splitter = grid.locator('[data-draki-splitter="true"]').nth(splitter_index)
        else:
            splitter = page.locator(idx_sel).first
            if splitter.count() == 0:
                splitter = page.locator('[data-draki-splitter="true"]').nth(splitter_index)

        splitter.scroll_into_view_if_needed()
        box = splitter.bounding_box()
        if box is None:
            raise AssertionError(f"Splitter index {splitter_index} has no bounding box")

        horizontal = splitter.evaluate(
            """(el) => {
                const parentAxis = el.parentElement ? el.parentElement.getAttribute('data-axis') : null;
                return parentAxis === 'horizontal' || el.getAttribute('aria-orientation') === 'horizontal';
            }"""
        )
        cx = box["x"] + box["width"] / 2.0
        cy = box["y"] + box["height"] / 2.0
        target_x = cx if horizontal else cx + delta_px
        target_y = cy + delta_px if horizontal else cy

        page.mouse.move(cx, cy)
        page.mouse.down()
        page.mouse.move(target_x, target_y, steps=12)
        page.mouse.up()
        self._event_count += 1
        self._wait_animation_frames(2)

    def scroll_container(self, test_id: str, scroll_top: float) -> None:
        locator = self._by_testid(test_id).first
        locator.scroll_into_view_if_needed()
        locator.evaluate(
            """(el, top) => {
                const target = (el.scrollHeight > el.clientHeight)
                    ? el
                    : (el.querySelector('[data-virtual-id]') || el);
                target.scrollTop = top;
                target.dispatchEvent(new Event('scroll'));
            }""",
            scroll_top,
        )
        self._event_count += 1
        self._wait_animation_frames(3)

    def resize_viewport(self, width: int, height: int) -> None:
        page = self._require_page()
        page.set_viewport_size({"width": width, "height": height})
        self._event_count += 1
        self._wait_animation_frames(3)

    def click_markdown_link(self, container_test_id: str, link_text: str) -> str:
        page = self._require_page()
        before_url = page.url
        container = self._by_testid(container_test_id).first
        container.scroll_into_view_if_needed()
        anchor = container.locator("a", has_text=link_text).first
        anchor.wait_for(state="visible", timeout=self._timeout_ms())
        href = anchor.get_attribute("href") or ""
        anchor.click()
        self._click_count += 1
        self._event_count += 1
        self._wait_animation_frames(2)
        after_url = page.url
        if after_url != before_url:
            raise AssertionError(
                f"Expected Markdown link {link_text!r} inside {container_test_id!r} to be intercepted "
                f"without navigation, but URL changed from {before_url!r} to {after_url!r}"
            )
        return href

    def _read_element_text(self, locator: Any) -> str | None:
        if locator.count() == 0:
            return None
        return str(
            locator.evaluate(
                """(el) => {
                    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
                        return el.value ?? '';
                    }
                    return (el.innerText || el.textContent || '').trim();
                }"""
            )
        )

    def wait_for_text(
        self,
        test_id: str,
        expected: str,
        *,
        contains: bool = False,
        nth: int = 0,
        window_label: str | None = None,
        timeout: float | None = None,
    ) -> str:
        del window_label
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_text: str | None = None
        while time.monotonic() < deadline:
            locator = self._by_testid(test_id)
            if locator.count() > nth:
                last_text = self._read_element_text(locator.nth(nth))
                if last_text is not None:
                    if (expected in last_text) if contains else (last_text == expected):
                        return last_text
            time.sleep(config.POLL_INTERVAL)
        mode = "contain" if contains else "equal"
        raise AssertionError(
            f"Expected data-testid={test_id!r} text to {mode} {expected!r}, got {last_text!r}"
        )

    def wait_for_keyed_row_text(
        self,
        key: str,
        test_id: str | None,
        expected: str,
        *,
        contains: bool = False,
        timeout: float | None = None,
    ) -> str:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_text: str | None = None
        while time.monotonic() < deadline:
            locator = (
                self._keyed_row_child_locator(key, test_id).first
                if test_id
                else self._keyed_row_locator(key).first
            )
            if locator.count() > 0:
                last_text = self._read_element_text(locator)
                if last_text is not None:
                    if (expected in last_text) if contains else (last_text == expected):
                        return last_text
            time.sleep(config.POLL_INTERVAL)
        mode = "contain" if contains else "equal"
        target = f"key={key!r} data-testid={test_id!r}" if test_id else f"key={key!r}"
        raise AssertionError(f"Expected keyed row ({target}) text to {mode} {expected!r}, got {last_text!r}")

    def wait_for_visible(
        self,
        test_id: str,
        *,
        nth: int = 0,
        timeout: float | None = None,
    ) -> None:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_state: dict[str, Any] | None = None
        while time.monotonic() < deadline:
            locator = self._by_testid(test_id)
            if locator.count() > nth:
                last_state = locator.nth(nth).evaluate(
                    """(el) => {
                        const rect = el.getBoundingClientRect();
                        let cur = el;
                        while (cur && cur.nodeType === Node.ELEMENT_NODE) {
                            const cs = getComputedStyle(cur);
                            const hidden =
                                cs.display === 'none'
                                || cs.visibility !== 'visible'
                                || parseFloat(cs.opacity) <= 0.1;
                            if (hidden) {
                                return {
                                    visible: false,
                                    display: cs.display,
                                    visibility: cs.visibility,
                                    opacity: cs.opacity,
                                    width: rect.width,
                                    height: rect.height,
                                };
                            }
                            cur = cur.parentElement;
                        }
                        return {
                            visible: rect.width > 0 && rect.height > 0,
                            display: getComputedStyle(el).display,
                            visibility: getComputedStyle(el).visibility,
                            opacity: getComputedStyle(el).opacity,
                            width: rect.width,
                            height: rect.height,
                        };
                    }"""
                )
                if last_state and last_state.get("visible") is True:
                    return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected data-testid={test_id!r} to become visible, last computed state={last_state!r}"
        )

    def wait_for_disabled(
        self,
        test_id: str,
        expected_disabled: bool,
        *,
        timeout: float | None = None,
    ) -> None:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_disabled: bool | None = None
        while time.monotonic() < deadline:
            locator = self._by_testid(test_id)
            if locator.count() > 0:
                last_disabled = bool(
                    locator.first.evaluate(
                        """(el) => {
                            if (el.matches('input, select, textarea, button, fieldset')) {
                                return Boolean(el.disabled) || el.getAttribute('aria-disabled') === 'true';
                            }
                            if (el.getAttribute('aria-disabled') === 'true' || el.hasAttribute('disabled')) {
                                return true;
                            }
                            const inner = el.querySelector('input, select, textarea, button');
                            if (inner) {
                                return Boolean(inner.disabled) || inner.getAttribute('aria-disabled') === 'true';
                            }
                            return false;
                        }"""
                    )
                )
                if last_disabled is expected_disabled:
                    return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected data-testid={test_id!r} disabled={expected_disabled}, got {last_disabled!r}"
        )

    def get_computed_style(self, test_id: str, prop: str, *, nth: int = 0) -> str:
        locator = self._by_testid(test_id).nth(nth)
        locator.wait_for(state="attached", timeout=self._timeout_ms())
        return str(
            locator.evaluate(
                """(el, p) => {
                    const cs = getComputedStyle(el);
                    return cs[p] || cs.getPropertyValue(p) || '';
                }""",
                prop,
            )
        ).strip()

    def capture_computed_style(self, test_id: str, prop: str) -> str:
        val = self.get_computed_style(test_id, prop)
        self._captured_styles[(test_id, prop)] = val
        return val

    def assert_computed_style_changed(
        self,
        test_id: str,
        prop: str,
        *,
        timeout: float | None = None,
    ) -> str:
        key = (test_id, prop)
        if key not in self._captured_styles:
            raise AssertionError(f"No captured style for ({test_id!r}, {prop!r})")
        previous = self._captured_styles[key]
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        current = previous
        while time.monotonic() < deadline:
            current = self.get_computed_style(test_id, prop)
            if current and current != previous:
                return current
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected computed {prop!r} on {test_id!r} to differ from {previous!r}, still {current!r}"
        )

    def assert_computed_px_approx(
        self,
        test_id: str,
        prop: str,
        expected_px: float,
        *,
        tolerance_px: float = 4.0,
        timeout: float | None = None,
    ) -> float:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_raw = ""
        while time.monotonic() < deadline:
            last_raw = self.get_computed_style(test_id, prop)
            m = _PX_VALUE_RE.match(last_raw)
            if m:
                actual = float(m.group(1))
                if abs(actual - expected_px) <= tolerance_px:
                    return actual
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected computed {prop!r} on {test_id!r} to be {expected_px:.1f}px "
            f"(±{tolerance_px:.1f}px), got {last_raw!r}"
        )

    def assert_computed_style_equals(
        self,
        test_id: str,
        prop: str,
        expected: str,
        *,
        timeout: float | None = None,
    ) -> str:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_raw = ""
        while time.monotonic() < deadline:
            last_raw = self.get_computed_style(test_id, prop)
            if last_raw == expected:
                return last_raw
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected computed {prop!r} on {test_id!r} to equal {expected!r}, got {last_raw!r}"
        )

    def assert_computed_transform_active(
        self,
        test_id: str,
        *,
        timeout: float | None = None,
    ) -> str:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_raw = ""
        while time.monotonic() < deadline:
            last_raw = self.get_computed_style(test_id, "transform")
            if is_non_identity_css_transform(last_raw):
                return last_raw
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected computed transform on {test_id!r} to be a non-identity matrix, got {last_raw!r}"
        )

    def assert_computed_color_equals(
        self,
        test_id: str,
        prop: str,
        expected_color: str,
        *,
        timeout: float | None = None,
    ) -> str:
        want = normalize_css_color(expected_color)
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_raw = ""
        while time.monotonic() < deadline:
            last_raw = self.get_computed_style(test_id, prop)
            if normalize_css_color(last_raw) == want:
                return last_raw
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected computed color {prop!r} on {test_id!r} to equal {want!r} "
            f"(from {expected_color!r}), got {last_raw!r}"
        )

    def capture_text(self, test_id: str) -> str:
        locator = self._by_testid(test_id).first
        locator.wait_for(state="attached", timeout=self._timeout_ms())
        text = self._read_element_text(locator) or ""
        self._captured_texts[test_id] = text
        return text

    def assert_text_changed(self, test_id: str, *, timeout: float | None = None) -> str:
        if test_id not in self._captured_texts:
            raise AssertionError(f"No captured text for {test_id!r}")
        previous = self._captured_texts[test_id]
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        current = previous
        while time.monotonic() < deadline:
            current = self._read_element_text(self._by_testid(test_id).first) or ""
            if current != previous:
                return current
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected data-testid={test_id!r} text to differ from {previous!r}, still {current!r}"
        )

    def get_pane_ratios(self, pane_grid_test_id: str) -> list[float]:
        grid = self._by_testid(pane_grid_test_id).first
        grid.wait_for(state="attached", timeout=self._timeout_ms())
        info = grid.evaluate(
            """(el) => {
                const horizontal = el.getAttribute('data-axis') === 'horizontal';
                const panes = Array.from(el.querySelectorAll('[data-draki-pane="true"]'));
                const sizes = panes.map((p) => {
                    const r = p.getBoundingClientRect();
                    return horizontal ? r.height : r.width;
                });
                const total = sizes.reduce((a, b) => a + b, 0);
                return panes.map((p, idx) => ({
                    attr: parseFloat(p.getAttribute('data-pane-ratio') || 'NaN'),
                    rendered: total > 0 ? (sizes[idx] / total) : NaN,
                }));
            }"""
        )
        if not info:
            raise AssertionError(f"No [data-draki-pane='true'] elements found in {pane_grid_test_id!r}")

        ratios: list[float] = []
        for idx, item in enumerate(info):
            attr_ratio = float(item["attr"])
            rendered_ratio = float(item["rendered"])
            if attr_ratio != attr_ratio:  # NaN check
                raise AssertionError(
                    f"Pane {idx} in {pane_grid_test_id!r} is missing numeric data-pane-ratio"
                )
            if rendered_ratio == rendered_ratio and abs(attr_ratio - rendered_ratio) > 0.08:
                raise AssertionError(
                    f"Pane {idx} in {pane_grid_test_id!r} data-pane-ratio={attr_ratio:.4f} "
                    f"diverges from rendered layout ratio={rendered_ratio:.4f}"
                )
            ratios.append(attr_ratio)
        return ratios

    def assert_pane_ratio_gt(
        self,
        pane_grid_test_id: str,
        pane_index: int,
        threshold: float,
        *,
        timeout: float | None = None,
    ) -> float:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_ratios: list[float] = []
        while time.monotonic() < deadline:
            last_ratios = self.get_pane_ratios(pane_grid_test_id)
            if len(last_ratios) > pane_index and last_ratios[pane_index] > threshold:
                return last_ratios[pane_index]
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected pane {pane_index} of {pane_grid_test_id!r} ratio > {threshold:.2f}, got {last_ratios}"
        )

    def assert_pane_ratio_lt(
        self,
        pane_grid_test_id: str,
        pane_index: int,
        threshold: float,
        *,
        timeout: float | None = None,
    ) -> float:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_ratios: list[float] = []
        while time.monotonic() < deadline:
            last_ratios = self.get_pane_ratios(pane_grid_test_id)
            if len(last_ratios) > pane_index and last_ratios[pane_index] < threshold:
                return last_ratios[pane_index]
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected pane {pane_index} of {pane_grid_test_id!r} ratio < {threshold:.2f}, got {last_ratios}"
        )

    def count_syntax_tokens(self, editor_test_id: str, token_class: str) -> int:
        cls_name = token_class.lstrip(".")
        locator = self._by_testid(editor_test_id).first
        locator.wait_for(state="attached", timeout=self._timeout_ms())
        count = locator.evaluate(
            """(el, cls) => {
                const wrap = el.closest('[data-draki-text-editor-wrapper="true"]');
                const layer = (wrap && wrap.querySelector('[data-draki-syntax-layer="true"]'))
                    || el.querySelector('[data-draki-syntax-layer="true"]');
                if (!layer) return -1;
                return layer.querySelectorAll('.' + cls).length;
            }""",
            cls_name,
        )
        if int(count) < 0:
            raise AssertionError(
                f"No [data-draki-syntax-layer='true'] found for editor {editor_test_id!r}"
            )
        return int(count)

    def assert_syntax_token_count_at_least(
        self,
        editor_test_id: str,
        token_class: str,
        minimum: int,
        *,
        timeout: float | None = None,
    ) -> int:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_count = 0
        while time.monotonic() < deadline:
            last_count = self.count_syntax_tokens(editor_test_id, token_class)
            if last_count >= minimum:
                return last_count
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected editor {editor_test_id!r} syntax layer to contain >= {minimum} "
            f".{token_class.lstrip('.')} tokens, got {last_count}"
        )

    def assert_syntax_layer_contains(
        self,
        editor_test_id: str,
        snippet: str,
        *,
        timeout: float | None = None,
    ) -> str:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_text = ""
        while time.monotonic() < deadline:
            locator = self._by_testid(editor_test_id).first
            if locator.count() > 0:
                last_text = str(
                    locator.evaluate(
                        """(el) => {
                            const wrap = el.closest('[data-draki-text-editor-wrapper="true"]');
                            const layer = (wrap && wrap.querySelector('[data-draki-syntax-layer="true"]'))
                                || el.querySelector('[data-draki-syntax-layer="true"]');
                            return layer ? (layer.textContent || '') : '';
                        }"""
                    )
                )
                if snippet in last_text:
                    return last_text
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected editor {editor_test_id!r} syntax layer to contain {snippet!r}, got {last_text!r}"
        )

    def get_virtual_rendered_indices(self, vlist_test_id: str) -> list[int]:
        locator = self._by_testid(vlist_test_id).first
        locator.wait_for(state="attached", timeout=self._timeout_ms())
        raw = locator.evaluate(
            """(el) => {
                const nodes = Array.from(el.querySelectorAll('[data-virtual-item-index]'));
                return nodes
                    .map((n) => parseInt(n.getAttribute('data-virtual-item-index') || '', 10))
                    .filter((v) => Number.isFinite(v));
            }"""
        )
        return sorted(int(v) for v in raw)

    def assert_virtual_window_bounded(
        self,
        vlist_test_id: str,
        *,
        max_rendered: int,
        expected_first: int | None = None,
        timeout: float | None = None,
    ) -> list[int]:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_indices: list[int] = []
        while time.monotonic() < deadline:
            last_indices = self.get_virtual_rendered_indices(vlist_test_id)
            if 0 < len(last_indices) < max_rendered and (
                expected_first is None or last_indices[0] == expected_first
            ):
                return last_indices
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected virtual list {vlist_test_id!r} to render 1..{max_rendered - 1} items "
            f"(first={expected_first}), got indices={last_indices}"
        )

    def assert_virtual_window_shifted(
        self,
        vlist_test_id: str,
        *,
        min_first_index: int,
        unmounted_index: int = 0,
        timeout: float | None = None,
    ) -> list[int]:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_indices: list[int] = []
        while time.monotonic() < deadline:
            last_indices = self.get_virtual_rendered_indices(vlist_test_id)
            if (
                last_indices
                and last_indices[0] >= min_first_index
                and unmounted_index not in last_indices
            ):
                return last_indices
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected virtual list {vlist_test_id!r} rendered indices to shift past "
            f"{min_first_index} with index {unmounted_index} unmounted, got {last_indices}"
        )

    def assert_virtual_item_measured_size(
        self,
        vlist_test_id: str,
        item_index: int,
        expected_size: float,
        *,
        tolerance: float = 1.0,
        timeout: float | None = None,
    ) -> float:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_info: dict[str, Any] = {}
        while time.monotonic() < deadline:
            locator = self._by_testid(vlist_test_id).first
            if locator.count() > 0:
                last_info = locator.evaluate(
                    """(el, idx) => {
                        const root = el.matches('[data-virtual-id]')
                            ? el
                            : el.querySelector('[data-virtual-id]');
                        const item = el.querySelector(
                            `[data-virtual-item-index="${CSS.escape(String(idx))}"]`
                        );
                        return {
                            measured: root ? root.getAttribute('data-virtual-measured') : null,
                            sizeAttr: item ? item.getAttribute('data-virtual-size') : null,
                            totalSize: root ? root.getAttribute('data-virtual-total-size') : null,
                        };
                    }""",
                    item_index,
                )
                size_raw = last_info.get("sizeAttr")
                if last_info.get("measured") == "true" and size_raw is not None:
                    try:
                        actual = float(size_raw)
                    except ValueError:
                        actual = math.nan
                    if math.isfinite(actual) and abs(actual - expected_size) <= tolerance:
                        return actual
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected virtual list {vlist_test_id!r} item {item_index} to report measured "
            f"data-virtual-size={expected_size:g} (±{tolerance:g}), got {last_info!r}"
        )

    def assert_virtual_total_size_gt(
        self,
        vlist_test_id: str,
        min_total_size: float,
        *,
        timeout: float | None = None,
    ) -> float:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last_info: dict[str, Any] = {}
        while time.monotonic() < deadline:
            locator = self._by_testid(vlist_test_id).first
            if locator.count() > 0:
                last_info = locator.evaluate(
                    """(el) => {
                        const root = el.matches('[data-virtual-id]')
                            ? el
                            : el.querySelector('[data-virtual-id]');
                        return {
                            measured: root ? root.getAttribute('data-virtual-measured') : null,
                            totalSize: root ? root.getAttribute('data-virtual-total-size') : null,
                        };
                    }"""
                )
                raw = last_info.get("totalSize")
                if last_info.get("measured") == "true" and raw is not None:
                    try:
                        actual = float(raw)
                    except ValueError:
                        actual = math.nan
                    if math.isfinite(actual) and actual > min_total_size:
                        return actual
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected virtual list {vlist_test_id!r} measured data-virtual-total-size > "
            f"{min_total_size:g}, got {last_info!r}"
        )

    def assert_ssr_hydrated_in_place(self, test_id: str = "counter-value") -> None:
        page = self._require_page()
        result = page.evaluate(
            """(tid) => {
                const initialMap = window.__drakiSsrInitialNodes ?? null;
                const initial = initialMap && Object.prototype.hasOwnProperty.call(initialMap, tid)
                    ? initialMap[tid]
                    : null;
                const current = document.querySelector(`[data-testid="${CSS.escape(tid)}"]`);
                return {
                    hasInitial: initial !== null,
                    hasCurrent: current !== null,
                    sameRef: initial !== null && current === initial,
                    currentText: current ? (current.textContent || '').trim() : null,
                };
            }""",
            test_id,
        )
        if not result.get("hasInitial"):
            raise AssertionError(
                f"window.__drakiSsrInitialNodes[{test_id!r}] was missing; SSR pre-rendered node not captured"
            )
        if not result.get("hasCurrent"):
            raise AssertionError(f"Post-hydration DOM node [data-testid={test_id!r}] not found")
        if not result.get("sameRef"):
            raise AssertionError(
                f"SSR hydration replaced [data-testid={test_id!r}] instead of hydrating in place"
            )

    def assert_ssr_node_mutated_in_place(
        self,
        expected_text: str,
        test_id: str = "counter-value",
        *,
        timeout: float | None = None,
    ) -> None:
        page = self._require_page()
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        last: dict[str, Any] = {}
        while time.monotonic() < deadline:
            last = page.evaluate(
                """(tid) => {
                    const initialMap = window.__drakiSsrInitialNodes ?? null;
                    const initial = initialMap && Object.prototype.hasOwnProperty.call(initialMap, tid)
                        ? initialMap[tid]
                        : null;
                    const current = document.querySelector(`[data-testid="${CSS.escape(tid)}"]`);
                    return {
                        sameRef: initial !== null && current === initial,
                        text: current ? (current.textContent || '').trim() : null,
                    };
                }""",
                test_id,
            )
            if last.get("sameRef") is True and last.get("text") == expected_text:
                return
            time.sleep(config.POLL_INTERVAL)
        raise AssertionError(
            f"Expected SSR DOM node [data-testid={test_id!r}] to remain the exact same reference "
            f"and mutate in place to {expected_text!r}, got {last!r}"
        )

    def assert_no_browser_errors(self) -> None:
        if self._browser_errors:
            formatted = "\n".join(self._browser_errors)
            raise AssertionError(f"Browser reported {len(self._browser_errors)} error(s):\n{formatted}")

    def save_screenshot(self, path: Path) -> Path | None:
        if self._page is None:
            return None
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            self._page.screenshot(path=str(path), full_page=True)
            return path if path.exists() else None
        except Exception as err:
            print(f"[draki-bdd] web screenshot capture failed: {err}")
            return None

    def export_recording(
        self,
        *,
        video_path: Path,
        trace_path: Path,
    ) -> RecordingMetrics:
        duration_s = (
            max(0.0, time.monotonic() - self._started_at)
            if self._started_at is not None
            else 0.0
        )
        metrics = RecordingMetrics(
            click_count=self._click_count,
            event_count=self._event_count,
            duration_ms=int(duration_s * 1000),
        )

        # Write JSON execution trace (console logs, errors, URL, mode, interaction counts).
        trace_path.parent.mkdir(parents=True, exist_ok=True)
        trace_payload = {
            "engine": "web",
            "mode": self._mode,
            "url": self._current_url,
            "duration_ms": metrics.duration_ms,
            "click_count": self._click_count,
            "event_count": self._event_count,
            "browser_errors": list(self._browser_errors),
            "console_logs": list(self._console_logs),
        }
        trace_path.write_text(json.dumps(trace_payload, indent=2), encoding="utf-8")
        metrics.trace_path = trace_path

        # Finalize Playwright page & context so Chromium flushes the .webm video cleanly.
        raw_video_path: Path | None = None
        if self._page is not None:
            time.sleep(0.25)
            video_handle = self._page.video
            try:
                self._page.close()
            except Exception:
                pass
            self._page = None
            if self._context is not None:
                try:
                    self._context.close()
                except Exception:
                    pass
                self._context = None
            if video_handle is not None:
                try:
                    candidate = Path(video_handle.path())
                    if candidate.is_file() and candidate.stat().st_size > 0:
                        raw_video_path = candidate
                except Exception:
                    raw_video_path = None

        if raw_video_path is None and self._video_tmp_dir is not None and self._video_tmp_dir.is_dir():
            webm_files = sorted(self._video_tmp_dir.glob("*.webm"))
            if webm_files and webm_files[0].stat().st_size > 0:
                raw_video_path = webm_files[0]

        if raw_video_path is not None:
            video_path.parent.mkdir(parents=True, exist_ok=True)
            saved = self._transcode_or_copy_video(raw_video_path, video_path)
            if saved is not None and saved.is_file() and saved.stat().st_size > 0:
                metrics.video_path = saved
                metrics.frame_count = max(1, int(round(duration_s * config.RECORD_FPS)))

        return metrics

    @staticmethod
    def _transcode_or_copy_video(src_webm: Path, target_mp4: Path) -> Path | None:
        ffmpeg = shutil.which("ffmpeg")
        if ffmpeg:
            cmd = [
                ffmpeg,
                "-y",
                "-i",
                str(src_webm),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                "-an",
                str(target_mp4),
            ]
            proc = subprocess.run(cmd, capture_output=True)
            if proc.returncode == 0 and target_mp4.is_file() and target_mp4.stat().st_size > 0:
                return target_mp4
        fallback_webm = target_mp4.with_suffix(".webm")
        shutil.copy2(src_webm, fallback_webm)
        return fallback_webm if fallback_webm.is_file() else None

    def read_logs(self) -> str:
        if self.log_path is not None and self.log_path.exists():
            return self.log_path.read_text(encoding="utf-8", errors="replace")
        return "\n".join(self._console_logs)

    def stop(self) -> None:
        if self in _ACTIVE_WEB_DRIVERS:
            _ACTIVE_WEB_DRIVERS.remove(self)
        if self._page is not None:
            try:
                self._page.close()
            except Exception:
                pass
            self._page = None
        if self._context is not None:
            try:
                self._context.close()
            except Exception:
                pass
            self._context = None
        if self._browser is not None:
            try:
                self._browser.close()
            except Exception:
                pass
            self._browser = None
        if self._playwright is not None:
            try:
                self._playwright.stop()
            except Exception:
                pass
            self._playwright = None
        if self._server is not None:
            try:
                self._server.stop()
            except Exception:
                pass
            self._server = None
        if self._video_tmp_dir is not None:
            shutil.rmtree(self._video_tmp_dir, ignore_errors=True)
            self._video_tmp_dir = None


WebAppDriver = WebShowcaseDriver
