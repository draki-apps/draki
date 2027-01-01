"""Backwards-compatible facade re-exporting WebAppDriver/WebShowcaseDriver from drivers.web."""

from __future__ import annotations

from .drivers.web import (
    WebAppDriver,
    WebShowcaseDriver,
    WebStaticServer,
    cleanup_registered_web_drivers,
    is_non_identity_css_transform,
    normalize_css_color,
)

__all__ = [
    "WebAppDriver",
    "WebShowcaseDriver",
    "WebStaticServer",
    "cleanup_registered_web_drivers",
    "is_non_identity_css_transform",
    "normalize_css_color",
]
