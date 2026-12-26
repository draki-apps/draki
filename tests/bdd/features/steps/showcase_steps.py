"""Thin Behave step definitions delegating all operations to DrakiAppDriver."""

from __future__ import annotations

import time

from behave import given, then, when


@given("the showcase application is running")
def step_launch_showcase(context) -> None:
    context.app.launch(title_hint="Draki Showcase")


@when('I click "{test_id}"')
def step_click(context, test_id: str) -> None:
    context.app.click(test_id)


@when('I click item {index:d} of "{test_id}"')
def step_click_nth(context, index: int, test_id: str) -> None:
    context.app.click(test_id, nth=index)


@when('I right-click "{test_id}"')
def step_right_click(context, test_id: str) -> None:
    context.app.right_click(test_id)


@when('I hover "{test_id}"')
def step_hover(context, test_id: str) -> None:
    context.app.hover(test_id)


@when('I type "{text}" into "{test_id}"')
def step_fill(context, text: str, test_id: str) -> None:
    context.app.fill(test_id, text, clear=True)


@when('I clear "{test_id}"')
def step_clear(context, test_id: str) -> None:
    context.app.fill(test_id, "", clear=True)


@when('I press "{key_combo}"')
def step_press_key(context, key_combo: str) -> None:
    context.app.press_key(key_combo)


@when('I drag slider "{test_id}" to {percent:d}%')
def step_drag_slider(context, test_id: str, percent: int) -> None:
    context.app.drag_slider(test_id, percent / 100.0)


@when('I scroll down {clicks:d} ticks on "{test_id}"')
def step_scroll_down(context, clicks: int, test_id: str) -> None:
    context.app.scroll_on(test_id, clicks=clicks)


@when("I wait {ms:d} ms")
def step_wait_ms(context, ms: int) -> None:
    time.sleep(ms / 1000.0)


@when("I wait for the layout to stabilize")
def step_wait_layout_stable(context) -> None:
    context.app.wait_until_layout_stable(min_wait=0.2, raise_on_timeout=True)


@when('I record the width of "{test_id}"')
def step_record_width(context, test_id: str) -> None:
    node = context.app.wait_for_node(test_id)
    context.measured_width = node.width


@when('I record the y position of item {index:d} of "{test_id}"')
def step_record_y_nth(context, index: int, test_id: str) -> None:
    node = context.app.wait_for_node(test_id, nth=index)
    context.measured_y = node.y


@when('I send DevTools router push to "{url}"')
def step_devtools_router_push(context, url: str) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "router_push", "url": url})


@when("I send DevTools router back")
def step_devtools_router_back(context) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "router_back"})


@when("I send DevTools router forward")
def step_devtools_router_forward(context) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "router_forward"})


@when('I send DevTools theme "{mode}"')
def step_devtools_theme(context, mode: str) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "theme_set", "mode": mode})


@when('I enable DevTools layout explain')
def step_enable_layout_explain(context) -> None:
    context.last_snapshot = context.app.devtools_command(
        {"type": "toggle_layout_explain", "enabled": True}
    )


@when('I disable DevTools layout explain')
def step_disable_layout_explain(context) -> None:
    context.last_snapshot = context.app.devtools_command(
        {"type": "toggle_layout_explain", "enabled": False}
    )


@when("I set DevTools animation time scale to {scale:f}")
def step_anim_time_scale(context, scale: float) -> None:
    context.last_snapshot = context.app.devtools_command(
        {"type": "anim_set_time_scale", "scale": scale}
    )


@when("I reset DevTools animation debug")
def step_anim_reset(context) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "anim_reset"})


@when('I set DevTools style override on "{test_id}" with bg "{hex_color}"')
def step_style_override(context, test_id: str, hex_color: str) -> None:
    node = context.app.wait_for_node(test_id)
    context.last_snapshot = context.app.devtools_command(
        {
            "type": "set_style_override",
            "node_id": node.node_id,
            "patch": {"bg": hex_color, "border_color": "#38bdf8", "border_width": 2.0},
        }
    )


@when("I clear DevTools style overrides")
def step_clear_style_overrides(context) -> None:
    context.last_snapshot = context.app.devtools_command({"type": "clear_style_override"})


@when('I write "{text}" to the system clipboard')
def step_write_clipboard(context, text: str) -> None:
    context.app.platform.clipboard_write(text)


@then('the current route should be "{pathname}"')
def step_assert_route(context, pathname: str) -> None:
    context.app.wait_for_route(pathname)


@then('the current theme should be "{mode}"')
def step_assert_theme(context, mode: str) -> None:
    context.app.wait_for_theme(mode)


@then('"{test_id}" should be visible')
def step_assert_visible(context, test_id: str) -> None:
    context.app.wait_for_node(test_id, visible=True)


@then('"{test_id}" should not be visible')
def step_assert_not_visible(context, test_id: str) -> None:
    context.app.wait_until_gone(test_id)


@then('"{test_id}" should have text "{expected}"')
def step_assert_text_exact(context, test_id: str, expected: str) -> None:
    context.app.wait_for_text(test_id, expected, contains=False)


@then('"{test_id}" should have empty text')
def step_assert_text_empty(context, test_id: str) -> None:
    context.app.wait_for_text(test_id, "", contains=False)


@then('"{test_id}" should not have text "{unexpected}"')
def step_assert_text_not_equal(context, test_id: str, unexpected: str) -> None:
    deadline = time.monotonic() + 5.0
    last_text: str | None = None
    while time.monotonic() < deadline:
        matching = [n for n in context.app.nodes(test_id) if n.is_visible]
        if matching:
            last_text = matching[0].text or ""
            if last_text != unexpected:
                return
        time.sleep(0.08)
    raise AssertionError(
        f"Expected data-testid={test_id!r} text to differ from {unexpected!r}, still {last_text!r}"
    )


@then('"{test_id}" should contain text "{expected}"')
def step_assert_text_contains(context, test_id: str, expected: str) -> None:
    context.app.wait_for_text(test_id, expected, contains=True)


@then('item {index:d} of "{test_id}" should have scrolled upward')
def step_assert_scrolled_upward(context, index: int, test_id: str) -> None:
    assert context.measured_y is not None, "no y position recorded beforehand"
    deadline = time.monotonic() + 5.0
    last_y: float | None = None
    while time.monotonic() < deadline:
        matching = [n for n in context.app.nodes(test_id) if n.is_visible]
        if len(matching) <= index:
            return
        last_y = matching[index].y
        # GPUI shifts screen-space y upward (smaller y); Iced culls scrolled-off top rows
        # so the new first visible row has a larger content-space y than the original top row.
        if last_y < context.measured_y - 5.0 or (
            index == 0 and last_y > context.measured_y + 20.0
        ):
            return
        time.sleep(0.08)
    raise AssertionError(
        f"Expected item {index} of {test_id!r} to scroll away from y={context.measured_y:.1f}px, "
        f"still y={last_y}"
    )


@then('there should be {count:d} visible "{test_id}" elements')
def step_assert_count(context, count: int, test_id: str) -> None:
    context.app.wait_for_count(test_id, count)


@then('the width of "{test_id}" should be smaller than recorded')
def step_assert_width_smaller(context, test_id: str) -> None:
    assert context.measured_width is not None, "no width recorded beforehand"
    deadline = time.monotonic() + 5.0
    last_w = context.measured_width
    while time.monotonic() < deadline:
        nodes = [n for n in context.app.nodes(test_id) if n.is_visible]
        if nodes:
            last_w = nodes[0].width
            if last_w < context.measured_width - 20.0:
                return
        time.sleep(0.08)
    raise AssertionError(
        f"Expected {test_id!r} width to shrink below {context.measured_width:.1f}px, "
        f"still {last_w:.1f}px"
    )


@then('the width of "{test_id}" should be larger than recorded')
def step_assert_width_larger(context, test_id: str) -> None:
    assert context.measured_width is not None, "no width recorded beforehand"
    deadline = time.monotonic() + 5.0
    last_w = context.measured_width
    while time.monotonic() < deadline:
        nodes = [n for n in context.app.nodes(test_id) if n.is_visible]
        if nodes:
            last_w = nodes[0].width
            if last_w > context.measured_width + 20.0:
                return
        time.sleep(0.08)
    raise AssertionError(
        f"Expected {test_id!r} width to grow above {context.measured_width:.1f}px, "
        f"still {last_w:.1f}px"
    )


@then('the DevTools snapshot should report layout_explain as {expected}')
def step_assert_layout_explain(context, expected: str) -> None:
    normalized = expected.strip().lower()
    if normalized not in ("true", "false"):
        raise ValueError(f"expected 'true' or 'false' for layout_explain, got {expected!r}")
    want = normalized == "true"
    snap = context.app.snapshot()
    actual = bool(snap.get("layout_explain"))
    assert actual is want, f"expected layout_explain={want}, got {actual}"


@then('the DevTools snapshot should have style override bg "{hex_color}" on "{test_id}"')
def step_assert_style_override_bg(context, hex_color: str, test_id: str) -> None:
    node = context.app.wait_for_node(test_id)
    snap = context.app.snapshot()
    overrides = snap.get("style_overrides", {})
    patch = overrides.get(node.node_id)
    assert patch is not None, f"no style override recorded for {node.node_id} ({overrides})"
    assert patch.get("bg") == hex_color, f"expected bg={hex_color!r}, got {patch!r}"


@then("the DevTools snapshot should have no style overrides")
def step_assert_no_style_overrides(context) -> None:
    snap = context.app.snapshot()
    overrides = snap.get("style_overrides", {})
    assert overrides == {}, f"expected empty style_overrides, got {overrides!r}"


@then("the DevTools snapshot should report anim_debug time_scale as {expected:f}")
def step_assert_anim_time_scale(context, expected: float) -> None:
    snap = context.app.snapshot()
    actual = float(snap.get("anim_debug", {}).get("time_scale", -1.0))
    assert abs(actual - expected) < 1e-3, f"expected time_scale={expected}, got {actual}"


@then('the DevTools snapshot page state should contain "{snippet}"')
def step_assert_page_state_contains(context, snippet: str) -> None:
    deadline = time.monotonic() + 5.0
    last_state = ""
    while time.monotonic() < deadline:
        snap = context.app.snapshot()
        last_state = str(snap.get("page_state_debug", ""))
        if snippet in last_state:
            return
        time.sleep(0.08)
    raise AssertionError(f"Expected page_state_debug to contain {snippet!r}, got {last_state!r}")


@then("the DevTools recorder should have captured frames")
def step_assert_recorder_frames(context) -> None:
    deadline = time.monotonic() + 6.0
    last_frames = 0
    while time.monotonic() < deadline:
        snap = context.app.snapshot()
        last_frames = int(snap.get("recorder", {}).get("frame_count", 0))
        if last_frames >= 2:
            return
        time.sleep(0.15)
    raise AssertionError(f"Expected recorder frame_count >= 2, got {last_frames}")


@then('the DevTools snapshot should report at least {count:d} live chart')
def step_assert_live_charts(context, count: int) -> None:
    deadline = time.monotonic() + 5.0
    last = 0
    while time.monotonic() < deadline:
        snap = context.app.snapshot()
        last = len(snap.get("live_charts", []))
        if last >= count:
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected at least {count} live charts in DevTools snapshot, got {last}")


@then('the system clipboard should equal "{expected}"')
def step_assert_clipboard_exact(context, expected: str) -> None:
    deadline = time.monotonic() + 5.0
    last = ""
    while time.monotonic() < deadline:
        last = context.app.platform.clipboard_read()
        if last == expected:
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected clipboard to equal {expected!r}, got {last!r}")


@then('the system clipboard should contain "{expected}"')
def step_assert_clipboard(context, expected: str) -> None:
    deadline = time.monotonic() + 5.0
    last = ""
    while time.monotonic() < deadline:
        last = context.app.platform.clipboard_read()
        if expected in last:
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected clipboard to contain {expected!r}, got {last!r}")


@then('a desktop notification with summary "{summary}" should be recorded')
def step_assert_notification(context, summary: str) -> None:
    deadline = time.monotonic() + 5.0
    last: list[tuple[str, str]] = []
    while time.monotonic() < deadline:
        last = context.app.platform.notifications()
        if any(summary in item[0] for item in last):
            return
        time.sleep(0.1)
    raise AssertionError(f"Expected notification summary {summary!r}, recorded: {last!r}")
