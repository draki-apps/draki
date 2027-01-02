"""Thin Behave step definitions delegating all showcase operations to OOP drivers and screens."""

from __future__ import annotations

import re
import time

from behave import given, then, when

from draki_bdd import config

_PERCENT_RE = re.compile(r"(-?\d+(?:\.\d+)?)\s*%")
_CHROME_PREFIXES = ("nav-", "toggle-", "theme-")
_MODAL_PREFIXES = ("modal-", "sidebar-")


def _focus_and_scroll_main_pane(app, sx: float, sy: float, *, direction: int) -> None:
    """Focus the native window, refresh post-focus geometry, and scroll ~240px in `direction` (+1 down, -1 up)."""
    platform = getattr(app, "platform", None)
    refresh_window = getattr(app, "refresh_window", None)
    if platform is None or refresh_window is None:
        return
    focus_refresh = getattr(app, "focus_and_refresh_window", None)
    if focus_refresh is not None:
        win = focus_refresh()
    else:
        win = refresh_window()
        platform.focus_window(win.wid)
        win = refresh_window()
    client = getattr(app, "client", None)
    if (
        getattr(app, "engine", "") == "gpui"
        and getattr(platform, "platform_name", "") == "macos"
        and client is not None
    ):
        # GPUI maps DevTools Scroll.delta_y to pixels, while MacOSBackend.scroll emits 3-line deltas.
        step_px = -60.0 if direction > 0 else 60.0
        for _ in range(4):
            client.command(
                {
                    "type": "inject_input",
                    "event": {
                        "action": "scroll",
                        "x": float(sx),
                        "y": float(sy),
                        "delta_x": 0.0,
                        "delta_y": step_px,
                    },
                }
            )
            time.sleep(0.02)
        return
    platform.scroll(sx, sy, clicks=4 * direction, win=win, client=client)


def _ensure_visible_in_scroll_area(app, test_id: str, *, nth: int = 0) -> None:
    """Scroll the main showcase ScrollArea only when `test_id` is culled outside the fold."""
    if test_id.startswith(_CHROME_PREFIXES) or test_id.startswith(_MODAL_PREFIXES):
        return
    platform = getattr(app, "platform", None)
    refresh_window = getattr(app, "refresh_window", None)
    if platform is None or refresh_window is None:
        return

    probe_deadline = time.monotonic() + 0.35
    res = app.devtools.nodes()
    matching = [n for n in res.for_window(None) if n.test_id == test_id and n.is_visible]
    while len(matching) <= nth and time.monotonic() < probe_deadline:
        time.sleep(config.POLL_INTERVAL)
        res = app.devtools.nodes()
        matching = [n for n in res.for_window(None) if n.test_id == test_id and n.is_visible]

    if len(matching) > nth:
        return

    vw = res.viewport_width or 1280.0
    vh = res.viewport_height or 800.0
    sidebar = next((n for n in res.nodes if n.test_id == "sidebar-panel" and n.is_visible), None)
    inspector = next(
        (n for n in res.nodes if n.test_id == "parallel-inspector" and n.is_visible),
        None,
    )
    pane_left = (sidebar.x + sidebar.width) if sidebar is not None else 236.0
    pane_right = inspector.x if inspector is not None else vw
    sx = (pane_left + pane_right) / 2.0
    sy = vh * 0.55

    for direction in (1, -1):
        prev_sig: tuple[tuple[str, int], ...] | None = None
        for _ in range(6):
            _focus_and_scroll_main_pane(app, sx, sy, direction=direction)
            time.sleep(0.16)
            res = app.devtools.nodes()
            visible_nodes = [n for n in res.for_window(None) if n.is_visible]
            matching = [n for n in visible_nodes if n.test_id == test_id]
            if len(matching) > nth:
                return
            sig = tuple((n.node_id, round(n.y)) for n in visible_nodes[:8])
            if prev_sig is not None and sig == prev_sig:
                break
            prev_sig = sig


def _ensure_scrollable_target_in_viewport(app, test_id: str, *, nth: int = 0) -> None:
    """Scroll the main showcase content pane if `test_id` is clipped or culled outside the fold."""
    if test_id.startswith(_CHROME_PREFIXES) or test_id.startswith(_MODAL_PREFIXES):
        return
    platform = getattr(app, "platform", None)
    refresh_window = getattr(app, "refresh_window", None)
    if platform is None or refresh_window is None:
        return

    probe_deadline = time.monotonic() + 0.35
    res = app.devtools.nodes()
    matching = [n for n in res.for_window(None) if n.test_id == test_id and n.is_visible]
    while len(matching) <= nth and time.monotonic() < probe_deadline:
        time.sleep(config.POLL_INTERVAL)
        res = app.devtools.nodes()
        matching = [n for n in res.for_window(None) if n.test_id == test_id and n.is_visible]

    vw = res.viewport_width or 1280.0
    vh = res.viewport_height or 800.0
    sidebar = next((n for n in res.nodes if n.test_id == "sidebar-panel" and n.is_visible), None)
    inspector = next(
        (n for n in res.nodes if n.test_id == "parallel-inspector" and n.is_visible),
        None,
    )
    pane_left = (sidebar.x + sidebar.width) if sidebar is not None else 236.0
    pane_right = inspector.x if inspector is not None else vw

    if len(matching) > nth:
        node = matching[nth]
        cx, cy = node.center
        if cx < pane_left or (56.0 <= cy <= vh - 84.0):
            return

    sx = (pane_left + pane_right) / 2.0
    sy = vh * 0.55
    prev_cy: float | None = matching[nth].center[1] if len(matching) > nth else None
    scrolled = False
    is_iced = getattr(app, "engine", "") == "iced"

    def _settle_after_scroll() -> None:
        if not scrolled:
            return
        wait_stable = getattr(app, "wait_until_layout_stable", None)
        if callable(wait_stable):
            wait_stable(
                timeout=1.5,
                min_wait=0.05,
                raise_on_timeout=False,
                require_frame_advance=is_iced,
            )

    for _ in range(6):
        if len(matching) > nth:
            cy = matching[nth].center[1]
            if 56.0 <= cy <= vh - 84.0:
                _settle_after_scroll()
                return
            direction = 1 if cy > vh - 84.0 else -1
        else:
            direction = 1

        before_seq = res.frame_seq
        _focus_and_scroll_main_pane(app, sx, sy, direction=direction)
        scrolled = True
        frame_deadline = time.monotonic() + 0.75
        time.sleep(0.12)

        res = app.devtools.nodes()
        while is_iced and res.frame_seq <= before_seq and time.monotonic() < frame_deadline:
            time.sleep(config.POLL_INTERVAL)
            res = app.devtools.nodes()
        vh = res.viewport_height or vh
        matching = [n for n in res.for_window(None) if n.test_id == test_id and n.is_visible]
        if len(matching) > nth:
            new_cy = matching[nth].center[1]
            if 56.0 <= new_cy <= vh - 84.0:
                _settle_after_scroll()
                return
            if prev_cy is not None and abs(new_cy - prev_cy) < 1.0 and 12.0 <= new_cy <= vh - 12.0:
                _settle_after_scroll()
                return
            prev_cy = new_cy

    _settle_after_scroll()


@given("the showcase application is running")
def step_launch_showcase(context) -> None:
    context.app.launch(title_hint="Draki Showcase")


@when('I click "{test_id}"')
def step_click(context, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
    context.app.click(test_id)


@when('I click item {index:d} of "{test_id}"')
def step_click_nth(context, index: int, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=index)
    context.app.click(test_id, nth=index)


@when('I right-click "{test_id}"')
def step_right_click(context, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
    context.app.right_click(test_id)


@when('I hover "{test_id}"')
def step_hover(context, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
    context.app.hover(test_id)


@when('I type "{text}" into "{test_id}"')
def step_fill(context, text: str, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
    context.app.fill(test_id, text, clear=True)


@when('I clear "{test_id}"')
def step_clear(context, test_id: str) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
    context.app.fill(test_id, "", clear=True)


@when('I press "{key_combo}"')
def step_press_key(context, key_combo: str) -> None:
    context.app.press_key(key_combo)


@when('I drag slider "{test_id}" to {percent:d}%')
def step_drag_slider(context, test_id: str, percent: int) -> None:
    _ensure_scrollable_target_in_viewport(context.app, test_id, nth=0)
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
    context.measured_width = context.app.wait_for_node(test_id).width


@when('I record the y position of item {index:d} of "{test_id}"')
def step_record_y_nth(context, index: int, test_id: str) -> None:
    context.measured_y = context.app.wait_for_node(test_id, nth=index).y


@when('I send DevTools router push to "{url}"')
def step_devtools_router_push(context, url: str) -> None:
    context.last_snapshot = context.devtools_screen.router_push(url, await_frame=True)


@when("I send DevTools router back")
def step_devtools_router_back(context) -> None:
    context.last_snapshot = context.devtools_screen.router_back(await_frame=True)


@when("I send DevTools router forward")
def step_devtools_router_forward(context) -> None:
    context.last_snapshot = context.devtools_screen.router_forward(await_frame=True)


@when('I send DevTools theme "{mode}"')
def step_devtools_theme(context, mode: str) -> None:
    context.last_snapshot = context.devtools_screen.set_theme(mode, await_frame=True)


@when("I enable DevTools layout explain")
def step_enable_layout_explain(context) -> None:
    context.last_snapshot = context.devtools_screen.set_layout_explain(True, await_frame=True)


@when("I disable DevTools layout explain")
def step_disable_layout_explain(context) -> None:
    context.last_snapshot = context.devtools_screen.set_layout_explain(False, await_frame=True)


@when("I set DevTools animation time scale to {scale:f}")
def step_anim_time_scale(context, scale: float) -> None:
    context.last_snapshot = context.devtools_screen.set_anim_time_scale(scale)


@when("I reset DevTools animation debug")
def step_anim_reset(context) -> None:
    context.last_snapshot = context.devtools_screen.reset_anim_debug()


@when('I set DevTools style override on "{test_id}" with bg "{hex_color}"')
def step_style_override(context, test_id: str, hex_color: str) -> None:
    context.devtools_screen.set_style_override(test_id, bg=hex_color, await_frame=True)


@when("I clear DevTools style overrides")
def step_clear_style_overrides(context) -> None:
    context.last_snapshot = context.devtools_screen.clear_style_overrides(await_frame=True)


@when('I write "{text}" to the system clipboard')
def step_write_clipboard(context, text: str) -> None:
    context.app.write_clipboard(text)


@then('the current route should be "{pathname}"')
def step_assert_route(context, pathname: str) -> None:
    context.app.wait_for_route(pathname)


@then('the current theme should be "{mode}"')
def step_assert_theme(context, mode: str) -> None:
    context.app.wait_for_theme(mode)


@then('"{test_id}" should be visible')
def step_assert_visible(context, test_id: str) -> None:
    _ensure_visible_in_scroll_area(context.app, test_id, nth=0)
    context.app.wait_for_node(test_id, visible=True)


@then('"{test_id}" should not be visible')
def step_assert_not_visible(context, test_id: str) -> None:
    context.app.wait_until_gone(test_id)


@then('"{test_id}" should have text "{expected}"')
def step_assert_text_exact(context, test_id: str, expected: str) -> None:
    _ensure_visible_in_scroll_area(context.app, test_id, nth=0)
    context.app.wait_for_text(test_id, expected, contains=False)


@then('"{test_id}" should have empty text')
def step_assert_text_empty(context, test_id: str) -> None:
    _ensure_visible_in_scroll_area(context.app, test_id, nth=0)
    context.app.wait_for_text(test_id, "", contains=False)


@then('"{test_id}" should not have text "{unexpected}"')
def step_assert_text_not_equal(context, test_id: str, unexpected: str) -> None:
    _ensure_visible_in_scroll_area(context.app, test_id, nth=0)
    context.app.wait_for_text_not_equal(test_id, unexpected)


@then('"{test_id}" should contain text "{expected}"')
def step_assert_text_contains(context, test_id: str, expected: str) -> None:
    _ensure_visible_in_scroll_area(context.app, test_id, nth=0)
    context.app.wait_for_text(test_id, expected, contains=True)


@then('"{test_id}" percentage should be between {low:d}% and {high:d}%')
def step_assert_percentage_between(context, test_id: str, low: int, high: int) -> None:
    if low > high:
        raise ValueError(f"Expected low <= high for percentage range, got {low}%..{high}%")
    timeout = config.UI_TIMEOUT
    deadline = time.monotonic() + timeout
    last_text: str | None = None
    while time.monotonic() < deadline:
        matching = [n for n in context.app.nodes(test_id) if n.is_visible]
        if matching:
            last_text = matching[0].text or ""
            m = _PERCENT_RE.search(last_text)
            if m is not None:
                pct = float(m.group(1))
                if low <= pct <= high:
                    return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(
        f"Expected data-testid={test_id!r} percentage between {low}% and {high}% "
        f"within {timeout:.1f}s, got {last_text!r}"
    )


@then('item {index:d} of "{test_id}" should have scrolled upward')
def step_assert_scrolled_upward(context, index: int, test_id: str) -> None:
    assert context.measured_y is not None, "no y position recorded beforehand"
    context.app.wait_for_scrolled_upward(test_id, context.measured_y, index=index)


@then('item {index:d} of "{test_id}" should not have scrolled')
def step_assert_not_scrolled(context, index: int, test_id: str) -> None:
    assert context.measured_y is not None, "no y position recorded beforehand"
    time.sleep(0.2)
    node = context.app.wait_for_node(test_id, nth=index)
    if abs(node.y - context.measured_y) > 2.0:
        raise AssertionError(
            f"Expected item {index} of {test_id!r} not to scroll from y={context.measured_y:.1f}px, "
            f"moved to y={node.y:.1f}px"
        )


@then('there should be {count:d} visible "{test_id}" elements')
def step_assert_count(context, count: int, test_id: str) -> None:
    if count > 0:
        _ensure_visible_in_scroll_area(context.app, test_id, nth=count - 1)
    context.app.wait_for_count(test_id, count)


@then('the width of "{test_id}" should be smaller than recorded')
def step_assert_width_smaller(context, test_id: str) -> None:
    assert context.measured_width is not None, "no width recorded beforehand"
    context.app.wait_for_width_smaller(test_id, context.measured_width)


@then('the width of "{test_id}" should be larger than recorded')
def step_assert_width_larger(context, test_id: str) -> None:
    assert context.measured_width is not None, "no width recorded beforehand"
    context.app.wait_for_width_larger(test_id, context.measured_width)


@then("the DevTools snapshot should report layout_explain as {expected}")
def step_assert_layout_explain(context, expected: str) -> None:
    normalized = expected.strip().lower()
    if normalized not in ("true", "false"):
        raise ValueError(f"expected 'true' or 'false' for layout_explain, got {expected!r}")
    context.devtools_screen.assert_layout_explain(normalized == "true")


@then('the DevTools snapshot should have style override bg "{hex_color}" on "{test_id}"')
def step_assert_style_override_bg(context, hex_color: str, test_id: str) -> None:
    context.devtools_screen.assert_style_override_bg(test_id, hex_color)


@then("the DevTools snapshot should have no style overrides")
def step_assert_no_style_overrides(context) -> None:
    context.devtools_screen.assert_no_style_overrides()


@then("the DevTools snapshot should report anim_debug time_scale as {expected:f}")
def step_assert_anim_time_scale(context, expected: float) -> None:
    context.devtools_screen.assert_anim_time_scale(expected)


@then('the DevTools snapshot page state should contain "{snippet}"')
def step_assert_page_state_contains(context, snippet: str) -> None:
    context.app.wait_for_page_state_contains(snippet)


@then("the DevTools recorder should have captured frames")
def step_assert_recorder_frames(context) -> None:
    context.app.wait_for_recorder_frames(minimum=2)


@then("the DevTools snapshot should report at least {count:d} live chart")
def step_assert_live_charts(context, count: int) -> None:
    context.app.wait_for_live_charts(minimum=count)


@then('the system clipboard should equal "{expected}"')
def step_assert_clipboard_exact(context, expected: str) -> None:
    context.app.wait_for_clipboard(expected, contains=False)


@then('the system clipboard should contain "{expected}"')
def step_assert_clipboard(context, expected: str) -> None:
    context.app.wait_for_clipboard(expected, contains=True)


@then('a desktop notification with summary "{summary}" should be recorded')
def step_assert_notification(context, summary: str) -> None:
    context.app.wait_for_notification(summary)
