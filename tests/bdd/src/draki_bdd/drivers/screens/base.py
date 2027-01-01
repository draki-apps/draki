"""Base OOP screen/page object modeled on the system under test."""

from __future__ import annotations

from ..base import BaseAppDriver


class BaseScreen:
    """Base screen wrapping a cross-backend [`BaseAppDriver`]."""

    def __init__(self, app: BaseAppDriver) -> None:
        self.app = app
