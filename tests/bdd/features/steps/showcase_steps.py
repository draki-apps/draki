"""Thin Behave step definitions delegating all showcase operations to OOP drivers and screens."""

from __future__ import annotations

import time

from behave import given, then, when


@given("the showcase application is running")
def step_launch_showcase(context) -> None:
    if context.engine == "web":
        context.app.launch(mode="fresh")
    else:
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
    context.app.wait_for_text_not_equal(test_id, unexpected)


@then('"{test_id}" should contain text "{expected}"')
def step_assert_text_contains(context, test_id: str, expected: str) -> None:
    context.app.wait_for_text(test_id, expected, contains=True)


@then('item {index:d} of "{test_id}" should have scrolled upward')
def step_assert_scrolled_upward(context, index: int, test_id: str) -> None:
    assert context.measured_y is not None, "no y position recorded beforehand"
    context.app.wait_for_scrolled_upward(test_id, context.measured_y, index=index)


@then('there should be {count:d} visible "{test_id}" elements')
def step_assert_count(context, count: int, test_id: str) -> None:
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
