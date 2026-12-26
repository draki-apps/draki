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
            self.assertIn("PASS", body)
            self.assertIn("FAIL", body)
            self.assertIn("AssertionError: boom", body)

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
                "    Given the showcase application is running\n",
                encoding="utf-8",
            )
            discovered = discover_scenarios(features)
            self.assertEqual(len(discovered), 2)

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

            # Updating gpui must preserve iced's recorded [x].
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


if __name__ == "__main__":
    unittest.main()
