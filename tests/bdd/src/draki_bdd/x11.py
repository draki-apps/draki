"""Backwards-compatible re-export of Linux X11 backend and WindowGeometry."""

from .platform_backend import LinuxX11Backend as X11Display
from .platform_backend import WindowGeometry

__all__ = ["WindowGeometry", "X11Display"]
