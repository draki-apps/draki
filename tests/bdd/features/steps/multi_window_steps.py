"""Thin Behave step definitions delegating multi-window scenarios to MultiWindowScreen."""

from __future__ import annotations

from behave import given, then, when


@given('the DevTools multi-window app is launched with policy "{policy}"')
def step_mw_launch_policy(context, policy: str) -> None:
    context.mw_screen.launch(policy=policy)


@given('the DevTools multi-window app is launched with initial windows "{initial}" under policy "{policy}"')
def step_mw_launch_initial(context, initial: str, policy: str) -> None:
    context.mw_screen.launch(policy=policy, initial=initial)


@when('I open the "{target}" secondary window via DevTools')
def step_mw_open_secondary(context, target: str) -> None:
    if target == "inspector":
        context.mw_screen.open_inspector()
    elif target == "notes":
        context.mw_screen.open_notes()
    else:
        raise ValueError(f"Unsupported secondary window target: {target!r}")


@when("I close all secondary windows via DevTools")
def step_mw_close_all_secondary(context) -> None:
    context.mw_screen.close_all_secondary()


@when("I navigate the inspector window to settings via DevTools")
def step_mw_nav_inspector_settings(context) -> None:
    context.mw_screen.navigate_inspector_to_settings()


@when("I rename the inspector window via DevTools")
def step_mw_rename_inspector(context) -> None:
    context.mw_screen.rename_inspector()


@when("I increment the inspector local counter via DevTools")
def step_mw_inc_inspector(context) -> None:
    context.mw_screen.increment_inspector_local()


@when("I close the notes window from inside itself via DevTools")
def step_mw_close_notes_self(context) -> None:
    context.mw_screen.close_notes_from_inside()


@when('I send DevTools focus_window "{label}"')
def step_mw_focus_window(context, label: str) -> None:
    context.mw_screen.focus_window(label)


@when('I send DevTools close_window "{label}"')
def step_mw_close_window(context, label: str) -> None:
    context.mw_screen.close_window(label)


@then('DevTools windows should report labels "{expected_csv}"')
def step_mw_assert_labels(context, expected_csv: str) -> None:
    labels = [item.strip() for item in expected_csv.split(",") if item.strip()]
    context.mw_screen.assert_window_labels(labels)


@then('DevTools windows should report focused window "{label}"')
def step_mw_assert_focused(context, label: str) -> None:
    context.app.wait_for_focused_window(label)


@then('DevTools window "{label}" should have route "{route}"')
def step_mw_assert_route(context, label: str, route: str) -> None:
    context.app.wait_for_window_route(label, route)


@then('DevTools window "{label}" should have title "{title}"')
def step_mw_assert_title(context, label: str, title: str) -> None:
    context.app.wait_for_window_title(label, title)


@then('DevTools window "{label}" page state should contain "{snippet}"')
def step_mw_assert_page_state(context, label: str, snippet: str) -> None:
    context.app.wait_for_page_state_contains(snippet, window_label=label)


@then('DevTools node "{test_id}" should belong exclusively to window "{owner}" and not "{other}"')
def step_mw_assert_node_isolation(context, test_id: str, owner: str, other: str) -> None:
    context.mw_screen.assert_window_nodes_isolated(
        window_label=owner,
        expected_test_id=test_id,
        absent_from_window=other,
    )


@then("the multi-window app should exit cleanly with code {expected_code:d}")
def step_mw_assert_exit(context, expected_code: int) -> None:
    context.mw_screen.assert_process_exits(expected_code)


@then('the multi-window app should remain running after window "{closed_label}" closes')
def step_mw_assert_running_without(context, closed_label: str) -> None:
    context.mw_screen.assert_process_still_running_without_window(closed_label)
