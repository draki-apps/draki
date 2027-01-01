"""Unified DevTools-driven multi-window application driver for Iced and GPUI."""

from __future__ import annotations

from pathlib import Path

from .. import config
from ..platform_backend import PlatformBackend
from .native import NativeAppDriver


class MultiWindowAppDriver(NativeAppDriver):
    """Drives `multi-window-iced` or `multi-window-gpui` via the unified DevTools protocol.

    Unlike the legacy X11-only harness with hardcoded pixel coordinates, every interaction
    and assertion flows through `draki-devtools` JSON-RPC 2.0 over IPC (`StateApi.windows`,
    `StateApi.nodes`, `StateApi.screenshot`, `ControlApi.click_node`, `focus_window`,
    `close_window`), so scenarios run identically across macOS, Linux, and Windows on both
    Iced and GPUI.
    """

    def __init__(
        self,
        *,
        engine: str,
        binary_path: Path | None = None,
        log_path: Path | None = None,
        fps: int = config.RECORD_FPS,
        platform_backend: PlatformBackend | None = None,
        record: bool = False,
    ) -> None:
        super().__init__(
            engine=engine,
            binary_path=binary_path or config.default_multi_window_binary_path(engine),
            log_path=log_path,
            fps=fps,
            platform_backend=platform_backend,
            record=record,
        )

    def launch_multi_window(
        self,
        *,
        policy: str = "primary",
        initial: str = "",
        timeout: float = config.UI_TIMEOUT,
        record: bool | None = None,
    ) -> None:
        extra_env: dict[str, str] = {"DRAKI_MULTI_WINDOW_POLICY": policy}
        if initial:
            extra_env["DRAKI_MULTI_WINDOW_INITIAL"] = initial
        super().launch(
            title_hint="Draki MultiWindow",
            timeout=timeout,
            extra_env=extra_env,
            record=record,
        )
        self.wait_for_window("main", require_frame=True, timeout=timeout)
