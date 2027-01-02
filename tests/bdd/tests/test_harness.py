"""Unit tests for the Draki BDD harness (artifacts, review dashboard, status tracker, backends)."""

from __future__ import annotations

import base64
import ctypes
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from draki_bdd import config
from draki_bdd.artifacts import ScenarioArtifacts, ScenarioRecord, generate_review_html
from draki_bdd.devtools_client import LiveNode, LiveNodesResponse
from draki_bdd.driver import DrakiAppDriver
from draki_bdd.platform_backend import (
    LinuxX11Backend,
    MacOSBackend,
    WindowGeometry,
    WindowsBackend,
    _Win32Input,
    button_int_to_name,
    create_platform_backend,
    parse_key_combo,
    resolve_win32_vk,
)
from draki_bdd.status_tracker import discover_scenarios, parse_existing_statuses, update_status_file


class HarnessUnitTests(unittest.TestCase):
    def test_artifacts_record_and_review_html_side_by_side(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for engine, passed in (("iced", True), ("gpui", False)):
                art = ScenarioArtifacts(
                    root,
                    feature="features/routing.feature",
                    scenario="Navigate across routes",
                    engine=engine,
                )
                vid = art.video_path(passed=passed)
                vid.write_bytes(b"fake-mp4")
                art.record_result(
                    ScenarioRecord(
                        feature="features/routing.feature",
                        scenario="Navigate across routes",
                        engine=engine,
                        passed=passed,
                        duration_s=2.4,
                        frame_count=32,
                        click_count=3,
                        event_count=45,
                        video_rel=vid.relative_to(root).as_posix(),
                        trace_rel=None,
                        screenshot_rel=None,
                        log_rel=None,
                        error=None if passed else "AssertionError: boom",
                    )
                )

            review = generate_review_html(root)
            body = review.read_text(encoding="utf-8")
            self.assertIn("Navigate across routes", body)
            self.assertIn("<strong>ICED</strong>", body)
            self.assertIn('<span class="badge pass">PASS</span>', body)
            self.assertIn("<strong>GPUI</strong>", body)
            self.assertIn('<span class="badge fail">FAIL</span>', body)
            self.assertIn('src="videos/success/Navigate_across_routes__iced.mp4"', body)
            self.assertIn('src="videos/failed/Navigate_across_routes__gpui.mp4"', body)
            self.assertIn("AssertionError: boom", body)

            # Verify drop_previous clears stale artifacts for gpui without touching iced.
            iced_art = ScenarioArtifacts(
                root,
                feature="features/routing.feature",
                scenario="Navigate across routes",
                engine="iced",
            )
            gpui_art = ScenarioArtifacts(
                root,
                feature="features/routing.feature",
                scenario="Navigate across routes",
                engine="gpui",
            )
            stale_failed = gpui_art.video_path(passed=False)
            stale_trace = gpui_art.trace_path(passed=True)
            stale_trace.write_text("{}", encoding="utf-8")
            self.assertTrue(stale_failed.exists())
            self.assertTrue(stale_trace.exists())
            gpui_art.drop_previous()
            self.assertFalse(stale_failed.exists())
            self.assertFalse(stale_trace.exists())
            self.assertTrue(iced_art.video_path(passed=True).exists())

            xss_art = ScenarioArtifacts(
                root,
                feature="features/xss.feature",
                scenario="Escape <script>alert(1)</script>",
                engine="iced",
            )
            xss_art.record_result(
                ScenarioRecord(
                    feature="features/xss.feature",
                    scenario="Escape <script>alert(1)</script>",
                    engine="iced",
                    passed=False,
                    duration_s=0.5,
                    frame_count=0,
                    click_count=0,
                    event_count=0,
                    video_rel=None,
                    trace_rel=None,
                    screenshot_rel=None,
                    log_rel=None,
                    error="<img src=x onerror=alert(1)>",
                )
            )
            escaped_html = generate_review_html(root).read_text(encoding="utf-8")
            self.assertNotIn("<script>alert(1)</script>", escaped_html)
            self.assertIn("&lt;script&gt;alert(1)&lt;/script&gt;", escaped_html)
            self.assertNotIn("<img src=x onerror=alert(1)>", escaped_html)
            self.assertIn("&lt;img src=x onerror=alert(1)&gt;", escaped_html)

    def test_status_tracker_preserves_other_engine_and_updates_executed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            features = root / "features"
            features.mkdir()
            (features / "sample.feature").write_text(
                "@iced @gpui\n"
                "Feature: Sample\n"
                "  Scenario: Both engines\n"
                "    Given the showcase application is running\n\n"
                "  @skip-gpui\n"
                "  Scenario: Iced only\n"
                "    Given the showcase application is running\n\n"
                "  Scenario Outline: Templated flow\n"
                "    Given the showcase application is running\n",
                encoding="utf-8",
            )
            discovered = discover_scenarios(features)
            self.assertEqual(len(discovered), 3)

            status_file = root / "BDD_STATUS.md"
            update_status_file(
                engine="iced",
                executed={("features/sample.feature", "Both engines"): True},
                summary_note="iced run (1/1 passed)",
                status_path=status_file,
                features_dir=features,
            )
            parsed = parse_existing_statuses(status_file)
            self.assertEqual(
                parsed[("features/sample.feature", "Both engines")],
                {"iced": "[x]", "gpui": "[?]"},
            )
            self.assertEqual(
                parsed[("features/sample.feature", "Iced only")],
                {"iced": "[?]", "gpui": "-"},
            )
            self.assertEqual(
                parsed[("features/sample.feature", "Templated flow")],
                {"iced": "[?]", "gpui": "[?]"},
            )

            # Updating gpui preserves iced [x], and reactivating @gpui flips '-' -> '[?]'.
            (features / "sample.feature").write_text(
                "@iced @gpui\n"
                "Feature: Sample\n"
                "  Scenario: Both engines\n"
                "    Given the showcase application is running\n\n"
                "  Scenario: Iced only\n"
                "    Given the showcase application is running\n",
                encoding="utf-8",
            )
            update_status_file(
                engine="gpui",
                executed={("features/sample.feature", "Both engines"): False},
                summary_note="gpui run (0/1 passed)",
                status_path=status_file,
                features_dir=features,
            )
            parsed2 = parse_existing_statuses(status_file)
            self.assertEqual(
                parsed2[("features/sample.feature", "Both engines")],
                {"iced": "[x]", "gpui": "[ ]"},
            )
            self.assertEqual(
                set(parsed2.keys()),
                {
                    ("features/sample.feature", "Both engines"),
                    ("features/sample.feature", "Iced only"),
                },
            )
            self.assertEqual(
                parsed2[("features/sample.feature", "Iced only")],
                {"iced": "[?]", "gpui": "[?]"},
            )

    def test_utf8_runner_env_for_windows_safety(self) -> None:
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "run_bdd_mod", config.BDD_ROOT / "scripts" / "run_bdd.py"
        )
        assert spec is not None and spec.loader is not None
        run_bdd_mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(run_bdd_mod)
        behave_env = run_bdd_mod._build_behave_env("gpui")
        self.assertEqual(behave_env["PYTHONUTF8"], "1")
        self.assertEqual(behave_env["PYTHONIOENCODING"], "utf-8")
        self.assertEqual(behave_env["DRAKI_BDD_ENGINE"], "gpui")

    def test_cross_platform_binary_path_and_key_helpers(self) -> None:
        with mock.patch.dict(
            os.environ,
            {"DRAKI_BDD_BIN": "", "CARGO_TARGET_DIR": "/tmp/custom-target"},
            clear=False,
        ):
            self.assertEqual(
                config.default_binary_path("iced", platform_name="linux"),
                Path("/tmp/custom-target/debug/showcase-iced"),
            )
            self.assertEqual(
                config.default_binary_path("gpui", platform_name="darwin"),
                Path("/tmp/custom-target/debug/showcase-gpui"),
            )
            self.assertEqual(
                config.default_binary_path("iced", platform_name="win32"),
                Path("/tmp/custom-target/debug/showcase-iced.exe"),
            )
            self.assertEqual(
                config.default_binary_path("gpui", platform_name="win32"),
                Path("/tmp/custom-target/debug/showcase-gpui.exe"),
            )

        self.assertEqual(
            config.resolve_artifacts_dir("tests/bdd/ci-artifacts"),
            (config.REPO_ROOT / "tests/bdd/ci-artifacts").resolve(),
        )
        self.assertEqual(config.resolve_artifacts_dir(""), config.BDD_ROOT / ".tmp")
        with tempfile.TemporaryDirectory() as tmp:
            priv_dir = Path(tmp) / "ci-artifacts"
            priv_dir.mkdir(mode=0o775)
            if os.name == "posix":
                priv_dir.chmod(0o775)
            resolved_priv = config.ensure_private_artifacts_dir(priv_dir)
            self.assertEqual(resolved_priv, priv_dir.resolve())
            if os.name == "posix":
                self.assertEqual(priv_dir.stat().st_mode & 0o777, 0o700)

        with mock.patch.dict(os.environ, {"DRAKI_BDD_BIN": "/opt/custom-bin"}, clear=False):
            self.assertEqual(config.default_binary_path("iced"), Path("/opt/custom-bin"))

        self.assertEqual(parse_key_combo("alt+Left"), (["alt"], "Left"))
        self.assertEqual(parse_key_combo("cmd+shift+a"), (["cmd", "shift"], "a"))
        self.assertEqual(parse_key_combo("BackSpace"), ([], "BackSpace"))
        for empty_combo in ("   ", "", "+++"):
            with self.assertRaisesRegex(ValueError, "Empty key combo"):
                parse_key_combo(empty_combo)

        self.assertEqual(button_int_to_name(1), "left")
        self.assertEqual(button_int_to_name(2), "middle")
        self.assertEqual(button_int_to_name(3), "right")
        self.assertEqual(button_int_to_name(9), "other")

        self.assertEqual(resolve_win32_vk("ctrl"), 0x11)
        self.assertEqual(resolve_win32_vk("BackSpace"), 0x08)
        self.assertEqual(resolve_win32_vk("Return"), 0x0D)
        self.assertEqual(resolve_win32_vk("Left"), 0x25)
        self.assertEqual(resolve_win32_vk("a"), ord("A"))
        self.assertEqual(resolve_win32_vk("7"), ord("7"))
        self.assertIsNone(resolve_win32_vk("UnknownKey"))

        # Verify Win32 INPUT struct size matches 40 bytes on 64-bit / 28 bytes on 32-bit Windows.
        expected_size = 40 if ctypes.sizeof(ctypes.c_void_p) == 8 else 28
        self.assertEqual(ctypes.sizeof(_Win32Input), expected_size)

        self.assertIsInstance(create_platform_backend("linux"), LinuxX11Backend)
        self.assertIsInstance(create_platform_backend("darwin"), MacOSBackend)

    def test_macos_backend_dispatches_expected_devtools_input_events_and_screenshot(self) -> None:
        class FakeClient:
            def __init__(self, *, frame_seq: int = 3, vw: float = 1280.0, vh: float = 820.0) -> None:
                self.commands: list[dict[str, object]] = []
                self.frame_seq = frame_seq
                self.vw = vw
                self.vh = vh
                self.frames: list[dict[str, str]] = [
                    {"png_base64": base64.b64encode(b"\x89PNG-old").decode("ascii")},
                    {"png_base64": base64.b64encode(b"\x89PNG-latest").decode("ascii")},
                ]

            def command(self, payload: dict[str, object]) -> dict[str, object]:
                self.commands.append(payload)
                return {}

            def nodes(self) -> LiveNodesResponse:
                return LiveNodesResponse(
                    frame_seq=self.frame_seq,
                    viewport_width=self.vw,
                    viewport_height=self.vh,
                    nodes=[],
                )

            def trace(self) -> dict[str, object]:
                return {"frames": self.frames}

        client = FakeClient()
        backend = MacOSBackend()
        win = backend.find_window(pid=42, client=client)  # type: ignore[arg-type]
        self.assertEqual(win, WindowGeometry(wid="macos-pid:42", x=0, y=0, width=1280, height=820))
        assert win is not None

        # Boundary checks for find_window.
        self.assertIsNone(backend.find_window(pid=42, client=None))
        self.assertIsNone(
            backend.find_window(pid=42, client=FakeClient(frame_seq=0))  # type: ignore[arg-type]
        )
        self.assertIsNone(
            backend.find_window(pid=42, client=FakeClient(vw=100.0, vh=100.0))  # type: ignore[arg-type]
        )

        with mock.patch("draki_bdd.platform_backend.time.sleep"):
            client.commands.clear()
            backend.click(100.0, 200.0, button=3, win=win, client=client)  # type: ignore[arg-type]
            self.assertTrue(all(c["type"] == "inject_input" for c in client.commands))
            click_events = [c["event"] for c in client.commands]
            self.assertGreaterEqual(len(click_events), 3)
            self.assertTrue(all(ev["action"] == "mouse_move" for ev in click_events[:-2]))  # type: ignore[index]
            self.assertEqual(click_events[-3], {"action": "mouse_move", "x": 100.0, "y": 200.0})
            self.assertEqual(
                click_events[-2:],
                [
                    {"action": "mouse_down", "x": 100.0, "y": 200.0, "button": "right"},
                    {"action": "mouse_up", "x": 100.0, "y": 200.0, "button": "right"},
                ],
            )

            client.commands.clear()
            backend.drag(10.0, 20.0, 90.0, 120.0, win=win, client=client, steps=3)  # type: ignore[arg-type]
            drag_events = [c["event"] for c in client.commands]
            down_idx = drag_events.index(
                {"action": "mouse_down", "x": 10.0, "y": 20.0, "button": "left"}
            )
            up_idx = drag_events.index(
                {"action": "mouse_up", "x": 90.0, "y": 120.0, "button": "left"}
            )
            self.assertGreater(up_idx, down_idx + 1)
            self.assertEqual(drag_events[up_idx - 1], {"action": "mouse_move", "x": 90.0, "y": 120.0})

            client.commands.clear()
            backend.scroll(100.0, 200.0, clicks=2, win=win, client=client)  # type: ignore[arg-type]
            scroll_down = [
                c["event"] for c in client.commands if c["event"]["action"] == "scroll"  # type: ignore[index]
            ]
            self.assertEqual(
                scroll_down,
                [
                    {"action": "scroll", "x": 100.0, "y": 200.0, "delta_x": 0.0, "delta_y": -3.0},
                    {"action": "scroll", "x": 100.0, "y": 200.0, "delta_x": 0.0, "delta_y": -3.0},
                ],
            )

            client.commands.clear()
            backend.scroll(100.0, 200.0, clicks=-1, win=win, client=client)  # type: ignore[arg-type]
            scroll_up = [
                c["event"] for c in client.commands if c["event"]["action"] == "scroll"  # type: ignore[index]
            ]
            self.assertEqual(
                scroll_up,
                [{"action": "scroll", "x": 100.0, "y": 200.0, "delta_x": 0.0, "delta_y": 3.0}],
            )

            client.commands.clear()
            backend.press_key("cmd+a", client=client)  # type: ignore[arg-type]
            self.assertEqual(
                client.commands,
                [
                    {
                        "type": "inject_input",
                        "event": {"action": "key_down", "key": "a", "modifiers": ["cmd"]},
                    },
                    {
                        "type": "inject_input",
                        "event": {"action": "key_up", "key": "a", "modifiers": ["cmd"]},
                    },
                ],
            )

            client.commands.clear()
            backend.type_text("ok", client=client)  # type: ignore[arg-type]
            self.assertEqual(
                client.commands,
                [
                    {"type": "inject_input", "event": {"action": "insert_text", "text": "o"}},
                    {"type": "inject_input", "event": {"action": "insert_text", "text": "k"}},
                ],
            )

        with self.assertRaisesRegex(RuntimeError, "requires an active DevToolsClient"):
            backend.press_key("cmd+a", client=None)

        with tempfile.TemporaryDirectory() as tmp:
            shot = backend.screenshot(Path(tmp) / "fail.png", client=client)  # type: ignore[arg-type]
            self.assertIsNotNone(shot)
            assert shot is not None
            self.assertEqual(shot.read_bytes(), b"\x89PNG-latest")
            self.assertIsNone(backend.screenshot(Path(tmp) / "none.png", client=None))
            client.frames = []
            self.assertIsNone(backend.screenshot(Path(tmp) / "empty.png", client=client))  # type: ignore[arg-type]

    def test_wait_until_layout_stable_waits_for_frame_advance_and_settled_bounds(self) -> None:
        def make_res(seq: int, width: float) -> LiveNodesResponse:
            return LiveNodesResponse(
                frame_seq=seq,
                viewport_width=1280.0,
                viewport_height=800.0,
                nodes=[
                    LiveNode(
                        node_id="1",
                        test_id="sidebar-panel",
                        tag="Container",
                        text="",
                        x=0.0,
                        y=0.0,
                        width=width,
                        height=800.0,
                    )
                ],
            )

        # Simulate Iced cold shader warm-up: frame_seq=1 stalls at collapsed width=64,
        # then expands 64 -> 150 -> 236 and settles across distinct rendered frames.
        sequence = [
            make_res(1, 64.0),  # initial_seq
            make_res(1, 64.0),  # stalled frame 1
            make_res(1, 64.0),  # still stalled frame 1 (must NOT count as stable)
            make_res(2, 150.0),  # animating
            make_res(3, 236.0),  # reaches openSize
            make_res(3, 236.0),  # duplicate frame 3 (must NOT count as second distinct frame)
            make_res(4, 236.0),  # distinct stable frame #1
            make_res(5, 236.0),  # distinct stable frame #2 -> returns
        ]

        class SequenceClient:
            def __init__(self, items: list[LiveNodesResponse]) -> None:
                self.items = items
                self.idx = 0

            def nodes(self) -> LiveNodesResponse:
                item = self.items[min(self.idx, len(self.items) - 1)]
                self.idx += 1
                return item

        driver = DrakiAppDriver(engine="iced", platform_backend=MacOSBackend())
        seq_client = SequenceClient(sequence)
        driver.client = seq_client  # type: ignore[assignment]
        with mock.patch("draki_bdd.drivers.native.time.sleep"):
            driver.wait_until_layout_stable(
                timeout=2.0,
                min_wait=0.0,
                interval=0.0,
                require_frame_advance=True,
            )
        self.assertEqual(seq_client.idx, len(sequence))

        # Without require_frame_advance (e.g. idle GPUI), constant frame_seq still settles cleanly.
        idle_client = SequenceClient([make_res(25, 236.0)] * 4)
        driver.client = idle_client  # type: ignore[assignment]
        with mock.patch("draki_bdd.drivers.native.time.sleep"):
            driver.wait_until_layout_stable(
                timeout=2.0,
                min_wait=0.0,
                interval=0.0,
                require_frame_advance=False,
            )
        self.assertEqual(idle_client.idx, 4)

        # Stuck frame_seq=1 under require_frame_advance=True must time out instead of passing early.
        stuck_client = SequenceClient([make_res(1, 64.0)])
        driver.client = stuck_client  # type: ignore[assignment]
        with self.assertRaisesRegex(AssertionError, "Layout did not stabilize"):
            driver.wait_until_layout_stable(
                timeout=0.05,
                min_wait=0.0,
                interval=0.01,
                require_frame_advance=True,
            )

    def test_windows_focus_window_and_driver_post_focus_geometry_refresh(self) -> None:
        backend = WindowsBackend.__new__(WindowsBackend)
        backend._user32 = mock.MagicMock()
        backend._kernel32 = mock.MagicMock()
        backend._cursor_screen = (640, 410)
        backend._init_prototypes()

        backend._user32.GetSystemMetrics.side_effect = lambda idx: 1280 if idx == 0 else 800
        backend._user32.GetForegroundWindow.return_value = 999
        backend._kernel32.GetCurrentThreadId.return_value = 101
        backend._user32.GetWindowThreadProcessId.return_value = 202
        backend._user32.AttachThreadInput.return_value = 1

        # 1. Non-iconic, in-bounds window skips SW_RESTORE and preserves position (SWP_NOMOVE=0x0002).
        backend._user32.IsIconic.return_value = 0
        in_bounds = WindowGeometry(wid="500", x=40, y=30, width=1024, height=645, scale=1.0)
        with (
            mock.patch.object(backend, "_window_geometry", return_value=in_bounds),
            mock.patch("draki_bdd.platform_backend.time.sleep"),
        ):
            backend.focus_window("500")
        backend._user32.ShowWindow.assert_not_called()
        first_swp = backend._user32.SetWindowPos.call_args_list[0].args
        self.assertEqual(first_swp[6], 0x0001 | 0x0002 | 0x0040)
        self.assertEqual(
            [c.args for c in backend._user32.AttachThreadInput.call_args_list],
            [(101, 202, 1), (101, 202, 0)],
        )

        # 2. Iconic, off-screen cascaded window restores via SW_RESTORE and moves to (0, 0) (no SWP_NOMOVE).
        backend._user32.reset_mock()
        backend._user32.GetSystemMetrics.side_effect = lambda idx: 1280 if idx == 0 else 800
        backend._user32.GetForegroundWindow.return_value = 999
        backend._user32.GetWindowThreadProcessId.return_value = 202
        backend._user32.AttachThreadInput.return_value = 1
        backend._user32.IsIconic.return_value = 1
        cascaded = WindowGeometry(wid="500", x=420, y=260, width=1024, height=645, scale=1.0)
        with (
            mock.patch.object(backend, "_window_geometry", return_value=cascaded),
            mock.patch("draki_bdd.platform_backend.time.sleep"),
        ):
            backend.focus_window("500")
        backend._user32.ShowWindow.assert_called_once()
        self.assertEqual(backend._user32.ShowWindow.call_args.args[1], 9)
        moved_swp = backend._user32.SetWindowPos.call_args_list[0].args
        self.assertEqual(moved_swp[2:5], (0, 0, 0))
        self.assertEqual(moved_swp[6], 0x0001 | 0x0040)

        # 3. Exception during foreground activation still detaches AttachThreadInput in finally block.
        backend._user32.reset_mock()
        backend._user32.GetSystemMetrics.side_effect = lambda idx: 1280 if idx == 0 else 800
        backend._user32.GetForegroundWindow.return_value = 999
        backend._user32.GetWindowThreadProcessId.return_value = 202
        backend._user32.AttachThreadInput.return_value = 1
        backend._user32.IsIconic.return_value = 0
        backend._user32.BringWindowToTop.side_effect = RuntimeError("win32 boom")
        with (
            mock.patch.object(backend, "_window_geometry", return_value=in_bounds),
            mock.patch("draki_bdd.platform_backend.time.sleep"),
            self.assertRaisesRegex(RuntimeError, "win32 boom"),
        ):
            backend.focus_window("500")
        self.assertEqual(
            [c.args for c in backend._user32.AttachThreadInput.call_args_list],
            [(101, 202, 1), (101, 202, 0)],
        )

        # 4. NativeAppDriver.focus_and_refresh_window returns post-focus relocated WindowGeometry.
        relocated = WindowGeometry(wid="500", x=0, y=0, width=1024, height=645, scale=1.0)
        fake_platform = mock.MagicMock()
        fake_platform.find_window.side_effect = [cascaded, relocated]
        drv = DrakiAppDriver(engine="gpui", platform_backend=fake_platform)
        drv._proc = mock.MagicMock(pid=777)
        refreshed = drv.focus_and_refresh_window()
        self.assertEqual(refreshed, relocated)
        self.assertEqual(drv.window, relocated)
        fake_platform.focus_window.assert_called_once_with("500")
        self.assertEqual(fake_platform.find_window.call_count, 2)

        # 5. WindowsBackend.smooth_move nudges by 1px (clamping `tx == 0` inward to `+1`) before
        #    re-targeting identical coordinates via real `_move_cursor_abs` -> Win32 I/O calls.
        backend._user32.reset_mock()
        backend._user32.GetSystemMetrics.side_effect = lambda idx: 1280 if idx == 0 else 800
        backend._cursor_screen = (640, 410)
        with mock.patch("draki_bdd.platform_backend.time.sleep"):
            backend.smooth_move(640.0, 410.0, win=relocated)
        self.assertEqual(
            [c.args for c in backend._user32.SetCursorPos.call_args_list],
            [(639, 410), (640, 410)],
        )
        self.assertEqual(backend._user32.SendInput.call_count, 2)
        self.assertEqual(backend._cursor_screen, (640, 410))

        backend._user32.SetCursorPos.reset_mock()
        backend._user32.SendInput.reset_mock()
        backend._cursor_screen = (0, 10)
        with mock.patch("draki_bdd.platform_backend.time.sleep"):
            backend.smooth_move(0.0, 10.0, win=relocated)
        self.assertEqual(
            [c.args for c in backend._user32.SetCursorPos.call_args_list],
            [(1, 10), (0, 10)],
        )
        self.assertEqual(backend._user32.SendInput.call_count, 2)
        self.assertEqual(backend._cursor_screen, (0, 10))


if __name__ == "__main__":
    unittest.main()
