"""Backwards-compatible facade re-exporting the OOP native driver and recording metrics."""

from __future__ import annotations

import time  # noqa: F401 - preserved for backwards-compatible callers

from .drivers.base import BaseAppDriver, RecordingMetrics
from .drivers.native import (
    _ACTIVE_DRIVERS,
    NativeAppDriver,
    _allocate_ipc_endpoint,
    cleanup_registered_drivers,
)

DrakiAppDriver = NativeAppDriver

__all__ = [
    "BaseAppDriver",
    "DrakiAppDriver",
    "NativeAppDriver",
    "RecordingMetrics",
    "_ACTIVE_DRIVERS",
    "_allocate_ipc_endpoint",
    "cleanup_registered_drivers",
]
