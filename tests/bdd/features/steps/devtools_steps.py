"""Thin Behave step definitions for cross-backend DevTools consistency scenarios."""

from __future__ import annotations

from behave import then, when


@when("I stop DevTools recording")
def step_devtools_stop_recording(context) -> None:
    context.last_snapshot = context.devtools_screen.stop_recording()


@when("I clear DevTools selected element")
def step_devtools_clear_selected(context) -> None:
    context.devtools_screen.select_element(None, await_frame=True)


@when("I pause DevTools animations")
def step_devtools_pause_anim(context) -> None:
    context.last_snapshot = context.devtools_screen.set_anim_paused(True)


@when("I send DevTools click_node on the backend primary counter button")
def step_devtools_click_primary_counter(context) -> None:
    target = "counter-inc" if context.engine == "web" else "contract-inc-btn"
    context.last_snapshot = context.devtools_screen.click_node(target, await_frame=True)


@when('I send DevTools type_into the backend editable input with "{text}"')
def step_devtools_type_backend_input(context, text: str) -> None:
    target = "code-editor" if context.engine == "web" else "task-input"
    context.last_snapshot = context.devtools_screen.type_into(
        target,
        text,
        clear=True,
        await_frame=True,
    )


@when("I send DevTools focus_input on the backend editable input")
def step_devtools_focus_backend_input(context) -> None:
    target = "code-editor" if context.engine == "web" else "task-input"
    context.last_snapshot = context.devtools_screen.focus_input(target, await_frame=True)


@when("I set DevTools style override on the backend primary heading with bg \"{hex_color}\"")
def step_style_override_backend_heading(context, hex_color: str) -> None:
    target = "engine-badge" if context.engine == "web" else "overview-heading"
    context.devtools_screen.set_style_override(target, bg=hex_color, await_frame=True)


@when("I select the backend primary heading in DevTools")
def step_select_backend_heading(context) -> None:
    target = "engine-badge" if context.engine == "web" else "overview-heading"
    context.devtools_screen.select_element(target, await_frame=True)


@then("DevTools health should report ok for the active engine")
def step_assert_devtools_health(context) -> None:
    context.devtools_screen.assert_health(context.engine)


@then("DevTools windows should report the primary main window with valid viewport")
def step_assert_devtools_primary_window(context) -> None:
    context.devtools_screen.assert_primary_window()


@then("DevTools live nodes should report visible tracked nodes on window main")
def step_assert_devtools_live_nodes_main(context) -> None:
    target = "engine-badge" if context.engine == "web" else "overview-heading"
    context.devtools_screen.assert_live_node(target, window_label="main")


@then("DevTools screenshot should return a valid PNG image")
def step_assert_devtools_screenshot_main(context) -> None:
    context.devtools_screen.assert_screenshot_png()


@then('DevTools screenshot for window "{window_label}" should return a valid PNG image')
def step_assert_devtools_screenshot_window(context, window_label: str) -> None:
    context.devtools_screen.assert_screenshot_png(window_label=window_label)


@then('DevTools screenshot for unknown window "{window_label}" should return not found')
def step_assert_devtools_screenshot_not_found(context, window_label: str) -> None:
    context.devtools_screen.assert_screenshot_window_not_found(window_label)


@then('the DevTools snapshot should have style override bg "{hex_color}" on the backend primary heading')
def step_assert_override_backend_heading(context, hex_color: str) -> None:
    target = "engine-badge" if context.engine == "web" else "overview-heading"
    context.devtools_screen.assert_style_override_bg(target, hex_color)


@then("the DevTools snapshot should report the backend primary heading as selected")
def step_assert_selected_backend_heading(context) -> None:
    target = "engine-badge" if context.engine == "web" else "overview-heading"
    context.devtools_screen.assert_selected_node(target)


@then("the DevTools snapshot should report no selected element")
def step_assert_no_selected_element(context) -> None:
    context.devtools_screen.assert_selected_node(None)


@then("the DevTools snapshot should report anim_debug paused as {expected}")
def step_assert_anim_paused(context, expected: str) -> None:
    normalized = expected.strip().lower()
    if normalized not in ("true", "false"):
        raise ValueError(f"expected 'true' or 'false' for anim_debug paused, got {expected!r}")
    context.devtools_screen.assert_anim_paused(normalized == "true")


@then("the backend primary counter should reflect the DevTools click")
def step_assert_backend_counter_incremented(context) -> None:
    target = "counter-value" if context.engine == "web" else "contract-count"
    context.app.wait_for_text(target, "Count: 1", contains=False)


@then('the backend editable input should have text "{expected}"')
def step_assert_backend_input_text(context, expected: str) -> None:
    target = "code-editor" if context.engine == "web" else "task-input"
    context.app.wait_for_text(target, expected, contains=False)
