"""Runtime configuration for Draki BDD scenarios across Linux, macOS, and Windows."""

from __future__ import annotations

import os
import sys
import tempfile
from pathlib import Path

BDD_ROOT = Path(__file__).resolve().parents[2]
REPO_ROOT = BDD_ROOT.parents[1]

ENGINE = os.environ.get("DRAKI_BDD_ENGINE", "iced").strip().lower()
RECORD_FPS = max(1, min(60, int(os.environ.get("DRAKI_BDD_FPS", "15"))))
UI_TIMEOUT = float(os.environ.get("DRAKI_BDD_TIMEOUT", "15.0"))
POLL_INTERVAL = float(os.environ.get("DRAKI_BDD_POLL_INTERVAL", "0.08"))
def resolve_artifacts_dir(raw: str | None = None) -> Path:
    """Resolve `DRAKI_BDD_ARTIFACTS_DIR` (relative paths anchor to REPO_ROOT)."""
    value = (os.environ.get("DRAKI_BDD_ARTIFACTS_DIR", "") if raw is None else raw).strip()
    if not value:
        return BDD_ROOT / ".tmp"
    p = Path(value)
    return p if p.is_absolute() else (REPO_ROOT / p).resolve()


def ensure_private_artifacts_dir(path: Path) -> Path:
    """Create `path` and enforce owner-only (`0o700`) permissions on POSIX for DevTools export."""
    path.mkdir(parents=True, exist_ok=True)
    if os.name == "posix" and not path.is_symlink():
        path.chmod(0o700)
    return path.resolve()


ARTIFACTS_DIR = resolve_artifacts_dir()


def default_iced_backend(platform_name: str | None = None) -> str:
    """Default `ICED_BACKEND` list: Windows tries `wgpu` first, then falls back to `tiny-skia`.

    Hosted Windows runners may lack a usable `wgpu` adapter; Iced walks the comma-separated
    list in order so the run still renders. Override via `DRAKI_BDD_ICED_BACKEND`.
    """
    plat = (platform_name or sys.platform).lower()
    return "wgpu,tiny-skia" if plat.startswith("win") else "wgpu"


ICED_BACKEND = os.environ.get("DRAKI_BDD_ICED_BACKEND", "").strip() or default_iced_backend()
_DEFAULT_NOTIFY_LOG = (
    "/tmp/draki-notifications.log"
    if sys.platform.startswith("linux")
    else str(Path(tempfile.gettempdir()) / "draki-notifications.log")
)
NOTIFICATIONS_LOG = Path(os.environ.get("DRAKI_BDD_NOTIFICATIONS_LOG", _DEFAULT_NOTIFY_LOG))


def default_binary_path(engine: str, *, platform_name: str | None = None) -> Path:
    """Resolve the compiled showcase binary for `engine` inside the active target dir."""
    env_override = os.environ.get("DRAKI_BDD_BIN", "").strip()
    if env_override:
        return Path(env_override)
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO_ROOT / "target")))
    bin_name = "showcase-iced" if engine == "iced" else "showcase-gpui"
    plat = (platform_name or sys.platform).lower()
    if plat.startswith("win"):
        bin_name = f"{bin_name}.exe"
    return target_dir / "debug" / bin_name


def default_multi_window_binary_path(engine: str, *, platform_name: str | None = None) -> Path:
    """Resolve the compiled multi-window binary for `engine` inside the active target dir."""
    env_override = os.environ.get("DRAKI_BDD_MW_BIN", "").strip()
    if env_override:
        return Path(env_override)
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", str(REPO_ROOT / "target")))
    bin_name = "multi-window-iced" if engine == "iced" else "multi-window-gpui"
    plat = (platform_name or sys.platform).lower()
    if plat.startswith("win"):
        bin_name = f"{bin_name}.exe"
    return target_dir / "debug" / bin_name


def resolve_default_codemap_path(
    engine: str,
    binary_path: Path,
    *,
    repo_root: Path = REPO_ROOT,
) -> Path | None:
    """Resolve the generated sidecar `.draki-codemap.json` matching `binary_path`, if present."""
    stem = binary_path.stem
    if not stem:
        return None
    candidate = repo_root / "examples" / stem / ".draki" / engine / f"{stem}.draki-codemap.json"
    return candidate if candidate.is_file() else None


