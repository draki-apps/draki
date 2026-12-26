"""Unit tests for the Draki BDD harness (artifacts, review dashboard, status tracker)."""

from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from draki_bdd.artifacts import ScenarioArtifacts, ScenarioRecord, generate_review_html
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

            # Verify drop_previous clears stale opposite-bucket artifacts and HTML escapes XSS.
            gpui_art = ScenarioArtifacts(
                root,
                feature="features/routing.feature",
                scenario="Navigate across routes",
                engine="gpui",
            )
            stale_failed = gpui_art.video_path(passed=False)
            self.assertTrue(stale_failed.exists())
            gpui_art.drop_previous()
            self.assertFalse(stale_failed.exists())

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
                parsed2[("features/sample.feature", "Iced only")],
                {"iced": "[?]", "gpui": "[?]"},
            )


if __name__ == "__main__":
    unittest.main()
