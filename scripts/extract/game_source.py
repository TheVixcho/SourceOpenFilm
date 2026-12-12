"""Where the game's files are read from (same rule as studio/src/game_source.rs).

Both sources are read only, and the user picks one (config "game_source":
"install", "clone", or "auto" = the clone when it exists):
- the game's own install, read in place by Source2Viewer-CLI;
- the project's clone, vpk_mirror/game/.
The other one is the fallback when the picked one is not available.

Nothing is written to either: outputs go inside the project, and every writer
checks its path with ensure_safe_output / refuses anything under steamapps.
"""
from __future__ import annotations

from pathlib import Path


def install_game_dir(deadlock_dir: str | Path | None) -> Path | None:
    """The `game` folder holding citadel/pak01_dir.vpk for the Deadlock folder
    the user picked (the install root, its game folder or game/citadel)."""
    if not deadlock_dir:
        return None
    d = Path(deadlock_dir).expanduser()
    for g in (d / "game", d, d.parent):
        if (g / "citadel" / "pak01_dir.vpk").is_file():
            return g
    return None


def resolve(cfg: dict, root: Path) -> None:
    """Point cfg["deadlock_vpk"] at the package to read, as the user chose in
    cfg["game_source"]. Raises SystemExit when neither source exists."""
    mirror_vpk = root / "vpk_mirror" / "game" / "citadel" / "pak01_dir.vpk"
    game = install_game_dir(cfg.get("deadlock_dir"))
    install_vpk = game / "citadel" / "pak01_dir.vpk" if game is not None else None
    clone = ("cloned_mirror", mirror_vpk) if mirror_vpk.is_file() else None
    install = ("direct_game", install_vpk) if install_vpk is not None else None
    order = (install, clone) if str(cfg.get("game_source", "auto")).lower() == "install" else (clone, install)
    for choice in order:
        if choice is not None:
            cfg["vpk_mode"], vpk = choice
            cfg["deadlock_vpk"] = str(vpk)
            return
    vpk = Path(cfg.get("deadlock_vpk") or "")
    if not vpk.is_file():
        raise SystemExit(
            "No Deadlock game files: set your Deadlock folder (Home or Settings -> Paths)."
        )
