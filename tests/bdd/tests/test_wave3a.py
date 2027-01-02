"""Unit tests for Wave 3A: CI video verification, Mock IO wiring, MP4 guarantees, parity fixes."""

from __future__ import annotations

import importlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any
from unittest import mock

from draki_bdd import config, devtools_client
from draki_bdd.artifacts import ScenarioArtifacts, ScenarioRecord
from draki_bdd.devtools_client import DevToolsClient, LiveNode, LiveWindowInfo, LiveWindowsResponse
from draki_bdd.drivers import MultiWindowAppDriver, NativeAppDriver, RecordingMetrics
from draki_bdd.platform_backend import WindowGeometry

BDD_ROOT = Path(__file__).resolve().parents[1]
CI_SUMMARY = BDD_ROOT / "scripts" / "ci_summary.py"


def _load_ci_summary():
    import importlib.util

    spec = importlib.util.spec_from_file_location("ci_summary_under_test", CI_SUMMARY)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _row(name: str, *, passed: bool = True, video_rel: str | None = None, engine: str = "iced") -> dict:
    return {
        "feature": "features/x.feature",
        "scenario": name,
        "engine": engine,
        "passed": passed,
        "duration_s": 1.0,
        "frame_count": 3,
        "click_count": 1,
        "event_count": 1,
        "video_rel": video_rel,
        "trace_rel": None,
        "screenshot_rel": None,
        "log_rel": None,
        "error": None if passed else "boom\nstack",
    }


class CiSummaryVerifyVideosTests(unittest.TestCase):
    def setUp(self) -> None:
        self.ci = _load_ci_summary()
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)

    def _write(self, rows: list[dict]) -> Path:
        path = self.root / "results.json"
        path.write_text(json.dumps({f"k{i}": r for i, r in enumerate(rows)}), encoding="utf-8")
        return path

    def _video(self, rel: str, data: bytes = b"\x00\x00\x00\x18ftypmp42") -> None:
        target = self.root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)

    def test_passes_when_all_scenarios_pass_with_non_empty_videos(self) -> None:
        self._video("videos/success/a.mp4")
        self._video("videos/success/b.mp4")
        path = self._write(
            [
                _row("a", video_rel="videos/success/a.mp4"),
                _row("b", video_rel="videos/success/b.mp4"),
            ]
        )
        self.assertEqual(self.ci.verify_videos(path), [])
        with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
            self.assertEqual(self.ci.main([str(path), "linux-iced", "--verify-videos"]), 0)

    def test_fails_on_missing_empty_or_absent_video(self) -> None:
        self._video("videos/success/empty.mp4", data=b"")
        path = self._write(
            [
                _row("missing", video_rel="videos/success/missing.mp4"),
                _row("empty", video_rel="videos/success/empty.mp4"),
                _row("novideo", video_rel=None),
            ]
        )
        problems = self.ci.verify_videos(path)
        self.assertEqual(len(problems), 3)
        self.assertTrue(any("missing on disk" in p for p in problems))
        self.assertTrue(any("empty" in p for p in problems))
        self.assertTrue(any("no video recorded" in p for p in problems))
        with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
            self.assertEqual(self.ci.main([str(path), "x", "--verify-videos"]), 1)

    def test_fails_on_failed_scenario_even_with_video(self) -> None:
        self._video("videos/failed/f.mp4")
        path = self._write([_row("f", passed=False, video_rel="videos/failed/f.mp4")])
        problems = self.ci.verify_videos(path)
        self.assertEqual(len(problems), 1)
        self.assertIn("scenario failed (boom)", problems[0])

    def test_fails_on_zero_executed_scenarios_or_missing_results(self) -> None:
        empty = self._write([])
        self.assertIn("no executed scenarios", self.ci.verify_videos(empty)[0])
        self.assertIn("not found", self.ci.verify_videos(self.root / "nope.json")[0])

    def test_artifacts_dir_override_and_non_verify_mode(self) -> None:
        other = self.root / "art"
        (other / "videos").mkdir(parents=True)
        (other / "videos" / "a.mp4").write_bytes(b"data")
        path = self._write([_row("a", video_rel="videos/a.mp4")])
        self.assertEqual(len(self.ci.verify_videos(path)), 1)
        self.assertEqual(self.ci.verify_videos(path, other), [])
        bad = self._write([_row("a", passed=False)])
        with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": ""}):
            self.assertEqual(self.ci.main([str(bad), "x"]), 0)

    def test_cli_exit_code_via_subprocess(self) -> None:
        self._video("videos/success/a.mp4")
        path = self._write([_row("a", video_rel="videos/success/a.mp4")])
        env = {k: v for k, v in os.environ.items() if k != "GITHUB_STEP_SUMMARY"}
        ok = subprocess.run(
            [sys.executable, str(CI_SUMMARY), str(path), "t", "--verify-videos"],
            capture_output=True,
            env=env,
        )
        self.assertEqual(ok.returncode, 0, ok.stderr)
        (self.root / "videos/success/a.mp4").unlink()
        bad = subprocess.run(
            [sys.executable, str(CI_SUMMARY), str(path), "t", "--verify-videos"],
            capture_output=True,
            env=env,
        )
        self.assertEqual(bad.returncode, 1)


class _FakeProc:
    def __init__(self, returncode: int | None = None) -> None:
        self.returncode = returncode
        self.pid = 4242

    def poll(self) -> int | None:
        return self.returncode


class _FakeRecorderClient:
    """Minimal DevTools client double supporting recorder snapshots/exports and close_window."""

    def __init__(self, *, frames: int = 5) -> None:
        self.frames = frames
        self.exports: list[tuple[str, Path]] = []
        self.closed: list[str] = []
        self.labels = ["main", "inspector"]

    def snapshot(self) -> dict[str, Any]:
        return {"recorder": {"frame_count": self.frames, "click_count": 2, "event_count": 7, "duration_ms": 900}}

    def windows(self) -> LiveWindowsResponse:
        return LiveWindowsResponse(
            focused_window="main",
            windows=[
                LiveWindowInfo(
                    label=lbl,
                    title=lbl,
                    route="/",
                    visible=True,
                    focused=False,
                    viewport_width=1.0,
                    viewport_height=1.0,
                    frame_seq=1,
                    page_state_debug="",
                )
                for lbl in self.labels
            ],
        )

    def export_recording(self, *, fmt: str, path: Path, draw_cursor: bool = True, timeout: float = 60.0):
        del draw_cursor, timeout
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"mp4-bytes" if fmt == "mp4" else b'{"frames":[]}')
        self.exports.append((fmt, path))
        return {}

    def close_window(self, label: str, *, await_frame: bool = False) -> dict[str, Any]:
        del await_frame
        self.closed.append(label)
        return {}

    def close(self) -> None:
        return


class MultiWindowRecordingTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)
        patcher = mock.patch.object(config, "ARTIFACTS_DIR", self.tmp / "art")
        patcher.start()
        self.addCleanup(patcher.stop)
        self.platform = mock.MagicMock()
        self.platform.uses_notification_log_env = False

    def _driver(
        self, policy: str = "primary", frames: int = 5
    ) -> tuple[MultiWindowAppDriver, _FakeRecorderClient]:
        drv = MultiWindowAppDriver(engine="gpui", binary_path=self.tmp / "bin", platform_backend=self.platform)
        drv.policy = policy
        drv.recording_enabled = True
        client = _FakeRecorderClient(frames=frames)
        drv.client = client  # type: ignore[assignment]
        drv._proc = _FakeProc(None)  # type: ignore[assignment]
        return drv, client

    def test_default_record_is_true(self) -> None:
        drv = MultiWindowAppDriver(engine="iced", binary_path=self.tmp / "bin", platform_backend=self.platform)
        self.assertTrue(drv.record)
        self.assertFalse(drv.mock_io)

    def test_launch_sets_record_out_and_mock_io_env(self) -> None:
        drv = MultiWindowAppDriver(engine="gpui", binary_path=self.tmp / "bin", platform_backend=self.platform)
        (self.tmp / "bin").write_text("x")
        captured: dict[str, Any] = {}

        def fake_popen(cmd, **kwargs):
            captured["env"] = kwargs["env"]
            return _FakeProc(None)

        with (
            mock.patch("draki_bdd.drivers.native.subprocess.Popen", side_effect=fake_popen),
            mock.patch("draki_bdd.drivers.native.DevToolsClient"),
            mock.patch.object(NativeAppDriver, "_wait_for_health"),
            mock.patch.object(NativeAppDriver, "_wait_for_first_frame"),
            mock.patch.object(NativeAppDriver, "wait_until_layout_stable"),
            mock.patch.object(MultiWindowAppDriver, "wait_for_window"),
        ):
            drv.launch_multi_window(policy="all-closed")
        env = captured["env"]
        self.assertEqual(env["DRAKI_DEVTOOLS_RECORD"], "1")
        self.assertTrue(env["DRAKI_DEVTOOLS_RECORD_OUT"].endswith("auto-exit.mp4"))
        self.assertEqual(Path(env["DRAKI_DEVTOOLS_RECORD_OUT"]), drv.record_out_path)
        self.assertEqual(env["DRAKI_MULTI_WINDOW_POLICY"], "all-closed")
        self.assertNotIn("DRAKI_MOCK_IO", env)
        drv.stop()

    def test_close_primary_stages_pre_exit_backup_then_promotes_after_exit(self) -> None:
        drv, client = self._driver("primary")
        drv.close_window("main")
        self.assertEqual(client.closed, ["main"])
        self.assertEqual([fmt for fmt, _ in client.exports], ["trace", "mp4"])
        self.assertTrue(drv._pre_exit_video and drv._pre_exit_video.stat().st_size > 0)

        drv._proc = _FakeProc(0)  # type: ignore[assignment]  # process terminated on close
        video, trace = self.tmp / "out" / "v.mp4", self.tmp / "out" / "t.json"
        metrics = drv.export_recording(video_path=video, trace_path=trace)
        self.assertEqual(video.read_bytes(), b"mp4-bytes")
        self.assertTrue(trace.exists())
        self.assertEqual(metrics.video_path, video)
        self.assertEqual(metrics.trace_path, trace)
        self.assertEqual((metrics.frame_count, metrics.click_count, metrics.event_count), (5, 2, 7))
        self.assertEqual(metrics.duration_ms, 900)
        staging = drv._staging_dir
        drv.stop()
        assert staging is not None
        self.assertFalse(staging.exists())

    def test_clean_exit_prefers_auto_saved_mp4_over_pre_exit_backup(self) -> None:
        drv, _client = self._driver("primary")
        drv.close_window("main")
        auto = drv._ensure_staging_dir() / "auto-exit.mp4"
        auto.write_bytes(b"auto-saved-on-drop")
        drv.record_out_path = auto
        drv._proc = _FakeProc(0)  # type: ignore[assignment]
        video = self.tmp / "v.mp4"
        metrics = drv.export_recording(video_path=video, trace_path=self.tmp / "t.json")
        self.assertEqual(video.read_bytes(), b"auto-saved-on-drop")
        self.assertEqual(metrics.video_path, video)
        self.assertGreaterEqual(metrics.frame_count, 1)

    def test_crashed_exit_falls_back_to_pre_exit_backup(self) -> None:
        drv, _client = self._driver("primary")
        drv.close_window("main")
        auto = drv._ensure_staging_dir() / "auto-exit.mp4"
        auto.write_bytes(b"partial")
        drv.record_out_path = auto
        drv._proc = _FakeProc(1)  # type: ignore[assignment]
        video = self.tmp / "v.mp4"
        drv.export_recording(video_path=video, trace_path=self.tmp / "t.json")
        self.assertEqual(video.read_bytes(), b"mp4-bytes")

    def test_process_exit_without_any_recording_reports_empty_metrics(self) -> None:
        drv, _client = self._driver("primary")
        drv._proc = _FakeProc(0)  # type: ignore[assignment]
        metrics = drv.export_recording(video_path=self.tmp / "v.mp4", trace_path=self.tmp / "t.json")
        self.assertEqual(metrics, RecordingMetrics())

    def test_all_closed_policy_stages_only_when_last_window_closes(self) -> None:
        drv, client = self._driver("all-closed")
        drv.close_window("main")
        self.assertEqual(client.exports, [])
        client.labels = ["inspector"]
        drv.close_window("inspector")
        self.assertEqual([fmt for fmt, _ in client.exports], ["trace", "mp4"])

    def test_wait_for_window_nudges_focus_when_background_window_stalls_at_frame_zero(self) -> None:
        drv = MultiWindowAppDriver(
            engine="iced", binary_path=self.tmp / "bin", platform_backend=self.platform
        )
        clock = [0.0]
        focused_calls: list[tuple[str, bool]] = []

        def fake_monotonic() -> float:
            return clock[0]

        def fake_sleep(dt: float) -> None:
            clock[0] += dt

        class _BackgroundMainClient:
            def __init__(self) -> None:
                self.present = True
                self.main_seq = 0
                self.fail_next_focus = False
                self.advance_on_focus = True
                self.polls_before_first_focus = 0

            def windows(self) -> LiveWindowsResponse:
                if not focused_calls:
                    self.polls_before_first_focus += 1
                wins = [
                    LiveWindowInfo(
                        label="inspector",
                        title="Draki MultiWindow · Inspector",
                        route="/inspector",
                        visible=True,
                        focused=self.main_seq == 0,
                        viewport_width=520.0,
                        viewport_height=420.0,
                        frame_seq=120,
                        page_state_debug="",
                    ),
                ]
                if self.present:
                    wins.insert(
                        0,
                        LiveWindowInfo(
                            label="main",
                            title="Draki MultiWindow · Main",
                            route="/",
                            visible=True,
                            focused=self.main_seq > 0,
                            viewport_width=760.0,
                            viewport_height=540.0,
                            frame_seq=self.main_seq,
                            page_state_debug="",
                        ),
                    )
                return LiveWindowsResponse(
                    focused_window="inspector" if self.main_seq == 0 else "main",
                    windows=wins,
                )

            def focus_window(self, label: str, *, await_frame: bool = True) -> dict[str, Any]:
                focused_calls.append((label, await_frame))
                if self.fail_next_focus:
                    self.fail_next_focus = False
                    raise RuntimeError("transient focus RPC error")
                if label == "main" and self.advance_on_focus:
                    self.main_seq = 1
                return {}

        client = _BackgroundMainClient()
        drv.client = client  # type: ignore[assignment]

        with (
            mock.patch.object(config, "POLL_INTERVAL", 0.08),
            mock.patch("draki_bdd.drivers.multi_window.time.monotonic", side_effect=fake_monotonic),
            mock.patch("draki_bdd.drivers.multi_window.time.sleep", side_effect=fake_sleep),
        ):
            # 1. require_frame=False returns immediately at frame_seq=0 without nudging focus.
            win_no_frame = drv.wait_for_window("main", require_frame=False, timeout=1.0)
            self.assertEqual(win_no_frame.frame_seq, 0)
            self.assertEqual(focused_calls, [])

            # 2. Absent window is never focus-nudged even after next_nudge elapses.
            client.present = False
            client.fail_next_focus = True
            with self.assertRaisesRegex(AssertionError, "Expected window 'main'"):
                drv.wait_for_window("main", require_frame=True, timeout=0.5)
            self.assertEqual(focused_calls, [])

            # 3. Stalled window waits past initial grace window, survives transient focus error, and recovers.
            client.present = True
            client.polls_before_first_focus = 0
            win = drv.wait_for_window("main", require_frame=True, timeout=1.0)
            self.assertEqual(win.label, "main")
            self.assertEqual(win.frame_seq, 1)
            self.assertGreater(client.polls_before_first_focus, 1)
            self.assertEqual(focused_calls, [("main", False), ("main", False)])

            # 4. Perpetually stalled window at frame_seq=0 raises AssertionError on timeout.
            focused_calls.clear()
            client.main_seq = 0
            client.advance_on_focus = False
            with self.assertRaisesRegex(
                AssertionError, r"Expected window 'main' \(require_frame=True\)"
            ):
                drv.wait_for_window("main", require_frame=True, timeout=0.6)
            self.assertGreaterEqual(len(focused_calls), 1)

    def test_secondary_close_and_keep_alive_do_not_stage(self) -> None:
        drv, client = self._driver("primary")
        drv.close_window("inspector")
        keep, keep_client = self._driver("keep-alive")
        keep.close_window("main")
        self.assertEqual(client.exports, [])
        self.assertEqual(keep_client.exports, [])

    def test_staging_waits_for_two_frames_and_skips_without_frames(self) -> None:
        drv, client = self._driver("primary", frames=0)
        with mock.patch("draki_bdd.drivers.multi_window.time.sleep"):
            self.assertFalse(drv.stage_pre_exit_recording(timeout=0.0))
        self.assertEqual(client.exports, [])
        self.assertIsNone(drv._pre_exit_video)


class MockIoTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.tmp = Path(self._tmp.name)
        self.platform = mock.MagicMock()

    def _driver(self, **kwargs: Any) -> NativeAppDriver:
        return NativeAppDriver(
            engine="iced", binary_path=self.tmp / "bin", platform_backend=self.platform, **kwargs
        )

    def test_scenario_artifacts_mock_io_paths(self) -> None:
        art = ScenarioArtifacts(self.tmp, feature="f", scenario="Copy text!", engine="gpui")
        base = self.tmp / "mock-io" / art.slug
        self.assertEqual(art.mock_io_dir(), base)
        self.assertTrue(base.is_dir())
        self.assertEqual(art.mock_io_seed_path(), base / "seed.json")
        self.assertEqual(art.mock_io_journal_path(), base / "journal.jsonl")

    def test_env_wiring_with_seed_and_cleanup_of_inherited_vars(self) -> None:
        mock_dir = self.tmp / "mock"
        drv = self._driver(mock_io=True, mock_io_seed={"clipboard": {"text": "hi"}}, mock_io_dir=mock_dir)
        drv.mock_io_journal_path.parent.mkdir(parents=True, exist_ok=True)
        drv.mock_io_journal_path.write_text("stale\n")
        env = {"DRAKI_MOCK_IO_SEED": "/stale"}
        drv._apply_mock_io_env(env, mock_io=None, mock_io_seed=None)
        self.assertEqual(env["DRAKI_MOCK_IO"], "1")
        self.assertEqual(env["DRAKI_MOCK_IO_DIR"], str(mock_dir))
        self.assertEqual(env["DRAKI_MOCK_IO_JOURNAL"], str(mock_dir / "journal.jsonl"))
        self.assertEqual(env["DRAKI_MOCK_IO_SEED"], str(mock_dir / "seed.json"))
        self.assertEqual(json.loads((mock_dir / "seed.json").read_text()), {"clipboard": {"text": "hi"}})
        self.assertFalse((mock_dir / "journal.jsonl").exists())

    def test_env_without_seed_and_disabled(self) -> None:
        drv = self._driver(mock_io_dir=self.tmp / "m")
        env = {"DRAKI_MOCK_IO": "1", "DRAKI_MOCK_IO_SEED": "/x"}
        drv._apply_mock_io_env(env, mock_io=None, mock_io_seed=None)
        self.assertEqual(env, {})
        drv._apply_mock_io_env(env, mock_io=True, mock_io_seed=None)
        self.assertEqual(env["DRAKI_MOCK_IO"], "1")
        self.assertNotIn("DRAKI_MOCK_IO_SEED", env)

    def test_launch_explicit_mock_io_sets_process_env(self) -> None:
        (self.tmp / "bin").write_text("x")
        drv = self._driver(mock_io_dir=self.tmp / "m")
        captured: dict[str, Any] = {}

        def fake_popen(cmd, **kwargs):
            captured["env"] = kwargs["env"]
            return _FakeProc(None)

        with (
            mock.patch.object(config, "ARTIFACTS_DIR", self.tmp / "art"),
            mock.patch("draki_bdd.drivers.native.subprocess.Popen", side_effect=fake_popen),
            mock.patch("draki_bdd.drivers.native.DevToolsClient"),
            mock.patch.object(NativeAppDriver, "_wait_for_health"),
            mock.patch.object(NativeAppDriver, "_wait_for_first_frame"),
            mock.patch.object(NativeAppDriver, "wait_until_layout_stable"),
        ):
            self.platform.uses_notification_log_env = False
            drv.launch(mock_io=True, mock_io_seed={"dialogs": {}})
        self.assertEqual(captured["env"]["DRAKI_MOCK_IO"], "1")
        self.assertEqual(captured["env"]["DRAKI_MOCK_IO_SEED"], str(drv.mock_io_seed_path))
        self.assertNotIn("DRAKI_DEVTOOLS_RECORD_OUT", captured["env"])
        drv.stop()

    def test_journal_parsing_ignores_missing_and_partial_lines(self) -> None:
        drv = self._driver(mock_io_dir=self.tmp / "m")
        self.assertEqual(drv.mock_io_journal(), [])
        journal = drv.mock_io_journal_path
        journal.parent.mkdir(parents=True)
        journal.write_text(
            json.dumps({"seq": 1, "plugin": "clipboard", "op": "write", "request": {"t": 1}, "response": {}})
            + "\n\nnot json\n[1,2]\n"
            + json.dumps({"seq": 2, "plugin": "dialog", "op": "pick_file", "request": {}, "response": {}})
            + '\n{"seq": 3, "plug',
            encoding="utf-8",
        )
        entries = drv.mock_io_journal()
        self.assertEqual([e["seq"] for e in entries], [1, 2])

    def test_wait_for_mock_io_match_and_timeout(self) -> None:
        drv = self._driver(mock_io_dir=self.tmp / "m")
        journal = drv.mock_io_journal_path
        journal.parent.mkdir(parents=True)
        lines = [
            {"seq": 1, "plugin": "clipboard", "op": "write", "request": {"text": "a"}, "response": {}},
            {"seq": 2, "plugin": "clipboard", "op": "write", "request": {"text": "b"}, "response": {}},
        ]
        journal.write_text("\n".join(json.dumps(x) for x in lines) + "\n", encoding="utf-8")
        hit = drv.wait_for_mock_io("clipboard", "write", match=lambda e: e["request"]["text"] == "b", timeout=0.5)
        self.assertEqual(hit["seq"], 2)
        self.assertEqual(drv.wait_for_mock_io("clipboard", "write", timeout=0.5)["seq"], 1)
        with self.assertRaises(AssertionError) as ctx:
            drv.wait_for_mock_io("dialog", "pick_file", timeout=0.1)
        self.assertIn("dialog.pick_file", str(ctx.exception))


class DragSliderParityTests(unittest.TestCase):
    def test_iced_and_gpui_both_perform_real_drag(self) -> None:
        for engine in ("iced", "gpui"):
            with self.subTest(engine=engine):
                platform = mock.MagicMock()
                drv = NativeAppDriver(engine=engine, binary_path=Path("/nonexistent"), platform_backend=platform)
                node = LiveNode("n", "vol", "Slider", "", 100.0, 40.0, 200.0, 20.0)
                win = WindowGeometry(wid="1", x=0, y=0, width=800, height=600)
                with (
                    mock.patch.object(NativeAppDriver, "_wait_for_stable_node", return_value=node),
                    mock.patch.object(NativeAppDriver, "refresh_window", return_value=win),
                    mock.patch("draki_bdd.drivers.native.time.sleep"),
                ):
                    drv.drag_slider("vol", 0.75)
                platform.click.assert_not_called()
                platform.drag.assert_called_once()
                args = platform.drag.call_args.args
                self.assertAlmostEqual(args[0], 100.0 + 200.0 * 0.15)
                self.assertAlmostEqual(args[2], 100.0 + 200.0 * 0.75)
                self.assertAlmostEqual(args[1], 50.0)
                self.assertAlmostEqual(args[3], 50.0)


class ConfigAndArtifactsTests(unittest.TestCase):
    def test_default_iced_backend_per_platform(self) -> None:
        self.assertEqual(config.default_iced_backend("win32"), "wgpu,tiny-skia")
        self.assertEqual(config.default_iced_backend("linux"), "wgpu")
        self.assertEqual(config.default_iced_backend("darwin"), "wgpu")

    def test_iced_backend_env_override_and_windows_default(self) -> None:
        try:
            with mock.patch.dict(os.environ, {"DRAKI_BDD_ICED_BACKEND": "tiny-skia"}):
                importlib.reload(config)
                self.assertEqual(config.ICED_BACKEND, "tiny-skia")
            env = {k: v for k, v in os.environ.items() if k != "DRAKI_BDD_ICED_BACKEND"}
            with mock.patch.dict(os.environ, env, clear=True):
                importlib.reload(config)
                self.assertEqual(config.ICED_BACKEND, config.default_iced_backend())
                with mock.patch.object(sys, "platform", "win32"):
                    importlib.reload(config)
                    self.assertEqual(config.ICED_BACKEND, "wgpu,tiny-skia")
        finally:
            importlib.reload(config)

    def test_results_json_written_atomically(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            art = ScenarioArtifacts(root, feature="f", scenario="s", engine="iced")
            record = ScenarioRecord("f", "s", "iced", True, 1.0, 2, 0, 0, None, None, None, None)
            replaced: list[tuple[str, str]] = []
            real_replace = os.replace

            def spy(src, dst):
                replaced.append((str(src), str(dst)))
                real_replace(src, dst)

            with mock.patch("draki_bdd.artifacts.os.replace", side_effect=spy):
                art.record_result(record)
            self.assertEqual(len(replaced), 1)
            self.assertEqual(replaced[0][1], str(root / "results.json"))
            self.assertNotEqual(replaced[0][0], replaced[0][1])
            self.assertEqual(sorted(p.name for p in root.iterdir()), ["results.json"])
            self.assertIn("f::s::iced", json.loads((root / "results.json").read_text()))


class WindowsPipeTimeoutTests(unittest.TestCase):
    def _client(self) -> DevToolsClient:
        client = DevToolsClient("ipc://draki-test", timeout=0.05)
        client._pipe_fd = 7
        return client

    def test_read_line_times_out_when_pipe_is_silent(self) -> None:
        client = self._client()
        with (
            mock.patch.object(devtools_client.sys, "platform", "win32"),
            mock.patch.object(devtools_client, "_peek_named_pipe_available", return_value=0),
            mock.patch.object(devtools_client.os, "read") as os_read,
        ):
            with self.assertRaises(TimeoutError):
                client._read_line()
            os_read.assert_not_called()

    def test_read_line_returns_once_bytes_arrive(self) -> None:
        client = self._client()
        peeks = iter([0, 0, 6])
        with (
            mock.patch.object(devtools_client.sys, "platform", "win32"),
            mock.patch.object(devtools_client, "_peek_named_pipe_available", side_effect=lambda fd: next(peeks)),
            mock.patch.object(devtools_client.os, "read", return_value=b'{"a"}\n') as os_read,
        ):
            self.assertEqual(client._read_line(1.0), b'{"a"}')
            os_read.assert_called_once_with(7, 6)

    def test_broken_pipe_surfaces_as_eof(self) -> None:
        client = self._client()
        with (
            mock.patch.object(devtools_client.sys, "platform", "win32"),
            mock.patch.object(devtools_client, "_peek_named_pipe_available", side_effect=OSError("broken")),
        ):
            with self.assertRaises(EOFError):
                client._read_line()


if __name__ == "__main__":
    unittest.main()
