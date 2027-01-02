"""Step definitions for Wave 2 form focus, multi-child button, flex axis, and motion unmount parity."""

from __future__ import annotations

import time

from behave import then, when

from draki_bdd import config


def _await_post_input_settle(app, before_seq: int, *, min_settle: float = 0.08) -> None:
    """Wait for at least one rendered frame (when possible) and layout stabilization after raw OS input."""
    devtools = getattr(app, "devtools", None)
    if devtools is not None:
        deadline = time.monotonic() + 0.6
        while time.monotonic() < deadline:
            if devtools.nodes().frame_seq > before_seq:
                break
            time.sleep(config.POLL_INTERVAL)
    wait_stable = getattr(app, "wait_until_layout_stable", None)
    if callable(wait_stable):
        wait_stable(
            timeout=1.0,
            min_wait=min_settle,
            raise_on_timeout=False,
            require_frame_advance=False,
        )


def _scroll_main_pane_until_visible(app, test_id: str) -> None:
    """Scroll the main showcase ScrollArea when `test_id` is culled below/above the viewport fold."""
    platform = getattr(app, "platform", None)
    refresh_window = getattr(app, "refresh_window", None)
    devtools = getattr(app, "devtools", None)
    if platform is None or refresh_window is None or devtools is None:
        return

    res = devtools.nodes()
    if any(n.test_id == test_id and n.is_visible for n in res.for_window(None)):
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
    client = getattr(app, "client", None)

    for direction in (1, -1):
        for _ in range(6):
            win = app.focus_and_refresh_window()
            if (
                getattr(app, "engine", "") == "gpui"
                and getattr(platform, "platform_name", "") == "macos"
                and client is not None
            ):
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
            else:
                platform.scroll(sx, sy, clicks=4 * direction, win=win, client=client)
            time.sleep(0.14)
            res = devtools.nodes()
            if any(n.test_id == test_id and n.is_visible for n in res.for_window(None)):
                return


@when('I type "{text}" into the focused control')
def step_type_into_focused_control(context, text: str) -> None:
    devtools = getattr(context.app, "devtools", None)
    before_seq = devtools.nodes().frame_seq if devtools is not None else 0
    context.app.focus_and_refresh_window()
    context.app.platform.type_text(text, client=context.app.client)
    _await_post_input_settle(context.app, before_seq)


@then('"{left_id}" and "{right_id}" should be aligned horizontally inside "{container_id}"')
def step_assert_horizontal_alignment_inside(
    context,
    left_id: str,
    right_id: str,
    container_id: str,
) -> None:
    _scroll_main_pane_until_visible(context.app, container_id)
    deadline = time.monotonic() + config.UI_TIMEOUT
    last_detail = ""
    while time.monotonic() < deadline:
        left_nodes = [n for n in context.app.nodes(left_id) if n.is_visible]
        right_nodes = [n for n in context.app.nodes(right_id) if n.is_visible]
        box_nodes = [n for n in context.app.nodes(container_id) if n.is_visible]
        if left_nodes and right_nodes and box_nodes:
            left = left_nodes[0]
            right = right_nodes[0]
            box = box_nodes[0]
            dy = abs(left.center[1] - right.center[1])
            group_mid_x = (left.x + (right.x + right.width)) / 2.0
            center_dx = abs(group_mid_x - box.center[0])
            inside_box = (
                left.x >= box.x - 1.0
                and right.x + right.width <= box.x + box.width + 1.0
                and left.y >= box.y - 1.0
                and left.y + left.height <= box.y + box.height + 1.0
                and right.y >= box.y - 1.0
                and right.y + right.height <= box.y + box.height + 1.0
            )
            non_overlapping = right.x >= left.x + left.width - 1.0
            last_detail = (
                f"left=({left.x:.1f},{left.y:.1f},{left.width:.1f}x{left.height:.1f}), "
                f"right=({right.x:.1f},{right.y:.1f},{right.width:.1f}x{right.height:.1f}), "
                f"box=({box.x:.1f},{box.y:.1f},{box.width:.1f}x{box.height:.1f}), "
                f"inside_box={inside_box}, non_overlapping={non_overlapping}, "
                f"dy={dy:.1f}, center_dx={center_dx:.1f}"
            )
            if inside_box and non_overlapping and dy <= 6.0 and center_dx <= 14.0:
                return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(
        f"Expected {left_id!r} and {right_id!r} to align horizontally and centered inside "
        f"{container_id!r} ({last_detail})"
    )


@then('the vertical gap between "{top_id}" and "{bottom_id}" should be at most {max_px:d} px')
def step_assert_vertical_gap_at_most(
    context,
    top_id: str,
    bottom_id: str,
    max_px: int,
) -> None:
    _scroll_main_pane_until_visible(context.app, bottom_id)
    deadline = time.monotonic() + config.UI_TIMEOUT
    last_gap: float | None = None
    while time.monotonic() < deadline:
        top_nodes = [n for n in context.app.nodes(top_id) if n.is_visible]
        bottom_nodes = [n for n in context.app.nodes(bottom_id) if n.is_visible]
        if top_nodes and bottom_nodes:
            top = top_nodes[0]
            bottom = bottom_nodes[0]
            last_gap = bottom.y - (top.y + top.height)
            if -2.0 <= last_gap <= float(max_px):
                return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(
        f"Expected vertical gap between {top_id!r} and {bottom_id!r} <= {max_px}px, got {last_gap}"
    )


@then('the vertical gap between "{top_id}" and "{bottom_id}" should be at least {min_px:d} px')
def step_assert_vertical_gap_at_least(
    context,
    top_id: str,
    bottom_id: str,
    min_px: int,
) -> None:
    _scroll_main_pane_until_visible(context.app, bottom_id)
    deadline = time.monotonic() + config.UI_TIMEOUT
    last_gap: float | None = None
    while time.monotonic() < deadline:
        top_nodes = [n for n in context.app.nodes(top_id) if n.is_visible]
        bottom_nodes = [n for n in context.app.nodes(bottom_id) if n.is_visible]
        if top_nodes and bottom_nodes:
            top = top_nodes[0]
            bottom = bottom_nodes[0]
            last_gap = bottom.y - (top.y + top.height)
            if last_gap >= float(min_px):
                return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(
        f"Expected vertical gap between {top_id!r} and {bottom_id!r} >= {min_px}px, got {last_gap}"
    )


@then('the width of "{child_id}" should be approximately {pct:d}% of "{parent_id}"')
def step_assert_relative_width_pct(
    context,
    child_id: str,
    pct: int,
    parent_id: str,
) -> None:
    _scroll_main_pane_until_visible(context.app, child_id)
    deadline = time.monotonic() + config.UI_TIMEOUT
    last_pct: float | None = None
    while time.monotonic() < deadline:
        child_nodes = [n for n in context.app.nodes(child_id) if n.is_visible]
        parent_nodes = [n for n in context.app.nodes(parent_id) if n.is_visible]
        if child_nodes and parent_nodes and parent_nodes[0].width > 0.0:
            last_pct = (child_nodes[0].width / parent_nodes[0].width) * 100.0
            if abs(last_pct - float(pct)) <= 6.0:
                return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(
        f"Expected width of {child_id!r} to be ~{pct}% of {parent_id!r} (±6%), got {last_pct}"
    )


@then('the height of "{test_id}" should be at least {min_px:d} px')
def step_assert_min_height_px(context, test_id: str, min_px: int) -> None:
    _scroll_main_pane_until_visible(context.app, test_id)
    deadline = time.monotonic() + config.UI_TIMEOUT
    last_h: float | None = None
    while time.monotonic() < deadline:
        nodes = [n for n in context.app.nodes(test_id) if n.is_visible]
        if nodes:
            last_h = nodes[0].height
            if last_h >= float(min_px):
                return
        time.sleep(config.POLL_INTERVAL)
    raise AssertionError(f"Expected height of {test_id!r} >= {min_px}px, got {last_h}")
