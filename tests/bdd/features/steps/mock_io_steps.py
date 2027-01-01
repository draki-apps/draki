"""Thin Behave step definitions for deterministic Mock IO seed launch and journal verification."""

from __future__ import annotations

import json
from typing import Any

from behave import given, then

_UNDERSCORE_JOURNAL_PLUGINS: dict[str, str] = {
    "secret-store": "secret_store",
    "global-hotkey": "global_hotkey",
    "single-instance": "single_instance",
}


def resolve_journal_plugin(plugin: str, op: str) -> str:
    """Normalize plugin names to the canonical `plugin` field recorded in MockIoHub's journal."""
    cleaned = plugin.strip()
    if cleaned in ("deep-link", "deep_link"):
        return "deep_link" if op.strip() == "take_initial_urls" else "deep-link"
    return _UNDERSCORE_JOURNAL_PLUGINS.get(cleaned, cleaned)


def _serialize_entry(entry: dict[str, Any]) -> str:
    return json.dumps(entry, ensure_ascii=False, sort_keys=True)


@given("the showcase application is running with mock IO seed")
def step_launch_showcase_with_mock_io_seed(context) -> None:
    raw_seed = (context.text or "").strip()
    seed: dict[str, Any] = json.loads(raw_seed) if raw_seed else {}
    if not isinstance(seed, dict):
        raise ValueError(f"Expected JSON object for mock IO seed, got {type(seed).__name__}")
    context.app.launch(title_hint="Draki Showcase", mock_io=True, mock_io_seed=seed)


# Register the longer `... containing "{snippet}"` pattern before `... op "{op}"` so Behave's
# greedy `{op}` placeholder never swallows `read" containing "snippet` on trailing quotes.
@then('the mock IO journal should record plugin "{plugin}" op "{op}" containing "{snippet}"')
def step_assert_mock_io_journal_op_containing(
    context,
    plugin: str,
    op: str,
    snippet: str,
) -> None:
    canonical = resolve_journal_plugin(plugin, op)
    context.app.wait_for_mock_io(
        canonical,
        op,
        match=lambda entry: snippet in _serialize_entry(entry),
    )


@then('the mock IO journal should record plugin "{plugin}" op "{op}"')
def step_assert_mock_io_journal_op(context, plugin: str, op: str) -> None:
    canonical = resolve_journal_plugin(plugin, op)
    context.app.wait_for_mock_io(canonical, op)


@then('the mock IO journal for plugin "{plugin}" op "{op}" should not contain "{forbidden}"')
def step_assert_mock_io_journal_redacted(
    context,
    plugin: str,
    op: str,
    forbidden: str,
) -> None:
    canonical = resolve_journal_plugin(plugin, op)
    context.app.wait_for_mock_io(canonical, op)
    matching = [
        entry
        for entry in context.app.mock_io_journal()
        if entry.get("plugin") == canonical and entry.get("op") == op
    ]
    assert matching, f"Expected at least one journal entry for {canonical}.{op}"
    for entry in matching:
        serialized = _serialize_entry(entry)
        if forbidden in serialized:
            raise AssertionError(
                f"Expected Mock IO journal for {canonical}.{op} to redact {forbidden!r}, "
                f"found in entry seq={entry.get('seq')}: {serialized}"
            )
