"""Behave step definitions delegating to MultiWindowDriver."""

from __future__ import annotations

import sys
import time
from pathlib import Path
from typing import Any

from behave import given, then, when

SUITE_ROOT = Path(__file__).resolve().parents[2]
if str(SUITE_ROOT) not in sys.path:
    sys.path.insert(0, str(SUITE_ROOT))

from driver import PRIMARY_BUTTON_COORDS, SECONDARY_CLOSE_COORDS, X11Window  # noqa: E402


@given('the multi-window app is launched with policy "{policy}"')
def step_launch_policy(context, policy: str) -> None:
    context.driver.launch(policy=policy)


@given('the multi-window app is launched with initial windows "{initial}" under policy "{policy}"')
def step_launch_with_initial(context, initial: str, policy: str) -> None:
    context.driver.launch(policy=policy, initial=initial)


@when('I click the "{button_name}" button in the primary window')
def step_click_primary_button(context, button_name: str) -> None:
    assert button_name in PRIMARY_BUTTON_COORDS, f"Unknown primary button {button_name!r}"
    rx, ry = PRIMARY_BUTTON_COORDS[button_name]
    context.driver.click_window_relative("Draki MultiWindow · Main", rx, ry)


@when('I click the close button inside the "{window_title}" window')
def step_click_secondary_close(context, window_title: str) -> None:
    assert window_title in SECONDARY_CLOSE_COORDS, f"Unknown secondary window {window_title!r}"
    rx, ry = SECONDARY_CLOSE_COORDS[window_title]
    context.driver.click_window_relative(window_title, rx, ry)


@when("I send multi-window command \"{kind}\" with payload '{payload}'")
def step_send_mw_command(context, kind: str, payload: str) -> None:
    resp = context.driver.http_post("/cmd", {"kind": kind, "payload": payload})
    assert resp.get("ok") is True, f"Command {kind!r} failed: {resp}"
    time.sleep(0.2)


@when('I close the X11 window titled "{title}"')
def step_close_x11_window(context, title: str) -> None:
    context.driver.close_x11_window(title)


@then("there should be {count:d} visible X11 app window")
@then("there should be {count:d} visible X11 app windows")
def step_assert_x11_count(context, count: int) -> None:
    context.driver.wait_for_window_count(count)


@then('an X11 window titled "{title}" should be visible')
def step_assert_x11_title(context, title: str) -> None:
    context.driver.wait_for_window_title(title)


@then('the X11 window "{title}" should have size roughly {width:d}x{height:d}')
def step_assert_x11_size(context, title: str, width: int, height: int) -> None:
    deadline = time.monotonic() + 8.0
    last_win: X11Window | None = None
    tolerance = 24
    while time.monotonic() < deadline:
        win = context.driver.wait_for_window_title(title, timeout=4.0)
        last_win = win
        if abs(win.width - width) <= tolerance and abs(win.height - height) <= tolerance:
            return
        time.sleep(0.12)
    raise AssertionError(
        f"Expected window {title!r} size roughly {width}x{height} (+/-{tolerance}px), "
        f"got {last_win}"
    )


@then('the multi-window registry should report labels "{expected_csv}"')
def step_assert_registry_labels(context, expected_csv: str) -> None:
    expected = [s.strip() for s in expected_csv.split(",") if s.strip()]
    deadline = time.monotonic() + 8.0
    last: list[str] = []
    while time.monotonic() < deadline:
        st = context.driver.state()
        last = st.get("labels", [])
        if last == expected:
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected registry labels {expected!r}, got {last!r}")


@then('the multi-window registry should report window "{label}" as ready')
def step_assert_window_ready(context, label: str) -> None:
    context.driver.wait_for_window_ready(label, timeout=8.0)


@then('the multi-window registry should report focused window "{label}"')
def step_assert_window_focused(context, label: str) -> None:
    deadline = time.monotonic() + 8.0
    last_focused: Any = None
    while time.monotonic() < deadline:
        st = context.driver.state()
        last_focused = st.get("focused")
        if last_focused == label:
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected focused window {label!r}, got {last_focused!r}")


@then('the multi-window registry should report route "{route}" for window "{label}"')
def step_assert_window_route(context, route: str, label: str) -> None:
    deadline = time.monotonic() + 8.0
    last_route = None
    while time.monotonic() < deadline:
        st = context.driver.state()
        for w in st.get("windows", []):
            if w.get("label") == label:
                last_route = w.get("route")
                if last_route == route:
                    return
        time.sleep(0.1)
    raise AssertionError(f"Expected window {label!r} route {route!r}, got {last_route!r}")


@then(
    'the multi-window event log should record a broadcast message on topic "{topic}" with payload "{payload}"'
)
def step_assert_broadcast_event(context, topic: str, payload: str) -> None:
    deadline = time.monotonic() + 8.0
    last_events: list[Any] = []
    while time.monotonic() < deadline:
        st = context.driver.state()
        last_events = st.get("events", [])
        for ev in last_events:
            if (
                ev.get("kind") == "message"
                and ev.get("from") == "main"
                and ev.get("to") is None
                and ev.get("topic") == topic
                and ev.get("payload") == payload
            ):
                return
        time.sleep(0.1)
    raise AssertionError(
        f"Expected broadcast message topic={topic!r} payload={payload!r}, events={last_events!r}"
    )


@then("the multi-window app process should exit cleanly with code {expected_code:d}")
def step_assert_exit_code(context, expected_code: int) -> None:
    code = context.driver.wait_for_exit(timeout=12.0)
    assert code == expected_code, f"Expected exit code {expected_code}, got {code}"


@then("the multi-window app process should remain running")
def step_assert_still_running(context) -> None:
    deadline = time.monotonic() + 8.0
    last_labels: list[str] = []
    while time.monotonic() < deadline:
        assert context.driver.is_running(), "Expected multi-window process to remain alive"
        st = context.driver.state()
        last_labels = st.get("labels", [])
        if "main" not in last_labels:
            health = context.driver.http_get("/health")
            assert health.get("ok") is True, f"Expected /health ok=True, got {health}"
            assert context.driver.is_running(), "Expected multi-window process to remain alive"
            return
        time.sleep(0.1)
    raise AssertionError(
        f"Expected primary window 'main' to close while process stayed alive, labels={last_labels!r}"
    )
