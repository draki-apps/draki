"""Runtime configuration for Draki BDD scenarios."""

from __future__ import annotations

import os
from pathlib import Path

BDD_ROOT = Path(__file__).resolve().parents[2]
REPO_ROOT = BDD_ROOT.parents[1]

ENGINE = os.environ.get("DRAKI_BDD_ENGINE", "iced").strip().lower()
RECORD_FPS = max(1, min(60, int(os.environ.get("DRAKI_BDD_FPS", "15"))))
UI_TIMEOUT = float(os.environ.get("DRAKI_BDD_TIMEOUT", "15.0"))
POLL_INTERVAL = float(os.environ.get("DRAKI_BDD_POLL_INTERVAL", "0.08"))
ARTIFACTS_DIR = Path(os.environ.get("DRAKI_BDD_ARTIFACTS_DIR", str(BDD_ROOT / ".tmp")))
ICED_BACKEND = os.environ.get("DRAKI_BDD_ICED_BACKEND", "tiny-skia")
NOTIFICATIONS_LOG = Path(os.environ.get("DRAKI_BDD_NOTIFICATIONS_LOG", "/tmp/draki-notifications.log"))


def default_binary_path(engine: str) -> Path:
    """Resolve the compiled showcase binary for `engine` inside the active target dir."""
    env_override = os.environ.get("DRAKI_BDD_BIN", "").strip()
    if env_override:
        return Path(env_override)
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO_ROOT / "target")))
    bin_name = "showcase-iced" if engine == "iced" else "showcase-gpui"
    return target_dir / "debug" / bin_name
