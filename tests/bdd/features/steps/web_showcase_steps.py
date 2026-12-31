"""Thin Behave step definitions delegating Web WASM E2E interactions to WebShowcaseDriver."""

from __future__ import annotations

from behave import given, then, when


@given('the Web WASM showcase is open in "{mode:w}" mode')
def step_open_web_showcase(context, mode: str) -> None:
    context.app.launch(mode=mode)


@when('in keyed row "{row_key}" I click "{test_id}"')
def step_click_in_keyed_row(context, row_key: str, test_id: str) -> None:
    context.app.click_in_keyed_row(row_key, test_id)


@when("I move the pointer away from web controls")
def step_unhover_web(context) -> None:
    context.app.unhover()


@when('I capture the computed "{prop}" of "{test_id}"')
def step_capture_computed_style(context, prop: str, test_id: str) -> None:
    context.app.capture_computed_style(test_id, prop)


@when('I capture the text of "{test_id}"')
def step_capture_text(context, test_id: str) -> None:
    context.app.capture_text(test_id)


@when('I search "{query}" and pick "{option}" in combobox "{test_id}"')
def step_search_pick_combobox(context, query: str, option: str, test_id: str) -> None:
    context.app.search_and_select_combobox(test_id, query, option)


@when('I select option "{value}" in "{test_id}"')
def step_select_option(context, value: str, test_id: str) -> None:
    context.app.select_option(test_id, value)


@when('I set slider "{test_id}" to {value:g}')
def step_set_slider(context, test_id: str, value: float) -> None:
    context.app.set_slider(test_id, value)


@when('I click the markdown link "{link_text}" inside "{test_id}" without navigating away')
def step_click_markdown_link(context, link_text: str, test_id: str) -> None:
    context.app.click_markdown_link(test_id, link_text)


@when('I drag splitter {splitter_index:d} of pane grid "{test_id}" by {delta_px:g} px')
def step_drag_splitter(context, splitter_index: int, test_id: str, delta_px: float) -> None:
    context.app.drag_splitter(splitter_index, delta_px, pane_grid_test_id=test_id)


@when('I scroll web container "{test_id}" to {scroll_top:g} px')
def step_scroll_web_container(context, test_id: str, scroll_top: float) -> None:
    context.app.scroll_container(test_id, scroll_top)


@when("I resize the browser viewport to {width:d}x{height:d}")
def step_resize_viewport(context, width: int, height: int) -> None:
    context.app.resize_viewport(width, height)


@then('the web element "{test_id}" should be visible')
def step_web_element_visible(context, test_id: str) -> None:
    context.app.wait_for_visible(test_id)


@then('keyed row "{row_key}" should contain text "{expected}"')
def step_keyed_row_contains_text(context, row_key: str, expected: str) -> None:
    context.app.wait_for_keyed_row_text(row_key, None, expected, contains=True)


@then('in keyed row "{row_key}" "{test_id}" should have text "{expected}"')
def step_keyed_row_child_text(context, row_key: str, test_id: str, expected: str) -> None:
    context.app.wait_for_keyed_row_text(row_key, test_id, expected, contains=False)


@then('the computed "{prop}" of "{test_id}" should be approximately {expected_px:g} px')
def step_computed_px_approx(context, prop: str, test_id: str, expected_px: float) -> None:
    context.app.assert_computed_px_approx(test_id, prop, expected_px)


@then('the computed "{prop}" of "{test_id}" should equal "{expected}"')
def step_computed_style_equals(context, prop: str, test_id: str, expected: str) -> None:
    context.app.assert_computed_style_equals(test_id, prop, expected)


@then('the computed "transform" of "{test_id}" should be an active matrix')
def step_computed_transform_active(context, test_id: str) -> None:
    context.app.assert_computed_transform_active(test_id)


@then('the computed color "{prop}" of "{test_id}" should equal "{expected_color}"')
def step_computed_color_equals(context, prop: str, test_id: str, expected_color: str) -> None:
    context.app.assert_computed_color_equals(test_id, prop, expected_color)


@then('the computed "{prop}" of "{test_id}" should differ from the captured value')
def step_computed_style_changed(context, prop: str, test_id: str) -> None:
    context.app.assert_computed_style_changed(test_id, prop)


@then('the web control "{test_id}" should be disabled')
def step_web_control_disabled(context, test_id: str) -> None:
    context.app.wait_for_disabled(test_id, True)


@then('the web control "{test_id}" should be enabled')
def step_web_control_enabled(context, test_id: str) -> None:
    context.app.wait_for_disabled(test_id, False)


@then('pane {pane_index:d} of "{test_id}" should have ratio greater than {threshold:g}')
def step_pane_ratio_gt(context, pane_index: int, test_id: str, threshold: float) -> None:
    context.app.assert_pane_ratio_gt(test_id, pane_index, threshold)


@then('pane {pane_index:d} of "{test_id}" should have ratio less than {threshold:g}')
def step_pane_ratio_lt(context, pane_index: int, test_id: str, threshold: float) -> None:
    context.app.assert_pane_ratio_lt(test_id, pane_index, threshold)


@then('editor "{test_id}" should render at least {minimum:d} "{token_class}" syntax tokens')
def step_editor_syntax_tokens(context, test_id: str, minimum: int, token_class: str) -> None:
    context.app.assert_syntax_token_count_at_least(test_id, token_class, minimum)


@then('editor "{test_id}" syntax layer should contain "{snippet}"')
def step_editor_syntax_layer_contains(context, test_id: str, snippet: str) -> None:
    context.app.assert_syntax_layer_contains(test_id, snippet)


@then(
    'virtual list "{test_id}" should render fewer than {max_rendered:d} items '
    "starting at index {first_index:d}"
)
def step_virtual_list_initial_window(
    context, test_id: str, max_rendered: int, first_index: int
) -> None:
    context.app.assert_virtual_window_bounded(
        test_id,
        max_rendered=max_rendered,
        expected_first=first_index,
    )


@then('virtual list "{test_id}" should remain windowed under {max_rendered:d} items')
def step_virtual_list_bounded(context, test_id: str, max_rendered: int) -> None:
    context.app.assert_virtual_window_bounded(test_id, max_rendered=max_rendered)


@then(
    'virtual list "{test_id}" should shift past index {min_first:d} '
    "and unmount index {unmounted_index:d}"
)
def step_virtual_list_shifted(
    context, test_id: str, min_first: int, unmounted_index: int
) -> None:
    context.app.assert_virtual_window_shifted(
        test_id,
        min_first_index=min_first,
        unmounted_index=unmounted_index,
    )


@then('virtual list "{test_id}" item {item_index:d} should report measured size {expected_size:g}')
def step_virtual_item_measured_size(
    context, test_id: str, item_index: int, expected_size: float
) -> None:
    context.app.assert_virtual_item_measured_size(test_id, item_index, expected_size)


@then('virtual list "{test_id}" total size should exceed the unmeasured estimate {estimate:g}')
def step_virtual_total_size_gt(context, test_id: str, estimate: float) -> None:
    context.app.assert_virtual_total_size_gt(test_id, estimate)


@then('"{test_id}" text should differ from the captured value')
def step_text_changed(context, test_id: str) -> None:
    context.app.assert_text_changed(test_id)


@then('the SSR DOM node "{test_id}" should be hydrated in place without replacement')
def step_ssr_hydrated_in_place(context, test_id: str) -> None:
    context.app.assert_ssr_hydrated_in_place(test_id)


@then('the SSR DOM node "{test_id}" should still be the same element with text "{expected}"')
def step_ssr_node_mutated_in_place(context, test_id: str, expected: str) -> None:
    context.app.assert_ssr_node_mutated_in_place(expected, test_id)


@then("the browser should have no console or page errors")
def step_no_browser_errors(context) -> None:
    context.app.assert_no_browser_errors()
