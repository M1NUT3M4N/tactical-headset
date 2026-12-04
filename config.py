"""Configuration persistence for Tactical Headset Brickwall Limiter."""

from __future__ import annotations

import json
import sys
from dataclasses import asdict, dataclass
from pathlib import Path


def _get_app_dir() -> Path:
    """Return directory beside the .exe when frozen (portable), or source root otherwise."""
    if getattr(sys, "frozen", False):
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parent


CONFIG_PATH = _get_app_dir() / "tactical_headset_settings.json"


@dataclass
class LimiterSettings:
    enabled: bool = True
    ceiling_db: float = -18.0  # -50.0 .. 0.0 dBFS
    floor_db: float = -60.0  # -60.0 (OFF) .. ceiling_db - 2.0 dBFS (quiet-sound upward boost target)
    recovery_ms: float = 300.0  # 50.0 .. 1000.0 ms (unified Hold + Release)
    ratio: float = 100.0  # >= 50.0 treated as infinity (brickwall)
    buffer_ms: int = 40  # 20 .. 100 ms (5 ms step; ring cushion + proportional WASAPI headroom)
    output_device: str = ""  # "" = Auto (Windows default non-VB-CABLE output)
    always_on_top: bool = False
    graph_enabled: bool = True

    def clamped(self) -> "LimiterSettings":
        self.ceiling_db = max(-50.0, min(0.0, float(self.ceiling_db)))
        self.floor_db = max(-60.0, min(self.ceiling_db - 2.0, float(self.floor_db)))
        self.recovery_ms = max(50.0, min(1000.0, float(self.recovery_ms)))
        self.ratio = max(2.0, min(100.0, float(self.ratio)))
        snapped_buf = int(round(float(self.buffer_ms) / 5.0) * 5)
        self.buffer_ms = max(20, min(100, snapped_buf))
        self.output_device = str(self.output_device or "").strip()
        self.graph_enabled = bool(self.graph_enabled)
        return self

    @property
    def hold_ms(self) -> float:
        """Internal hold portion (~27% of recovery, capped at 150ms to prevent gunfire pumping)."""
        return min(150.0, self.recovery_ms * 0.27)

    @property
    def release_ms(self) -> float:
        """Internal smooth release portion (~73% of recovery)."""
        return max(35.0, self.recovery_ms - self.hold_ms)


def load_settings(path: Path = CONFIG_PATH) -> LimiterSettings:
    if not path.exists():
        return LimiterSettings()
    try:
        raw = json.loads(path.read_text(encoding="utf-8"))
        # Migrate legacy hold_ms + release_ms cleanly if present
        if "recovery_ms" not in raw and ("hold_ms" in raw or "release_ms" in raw):
            raw["recovery_ms"] = float(raw.get("hold_ms", 80.0)) + float(raw.get("release_ms", 220.0))
        valid_fields = {f for f in LimiterSettings.__dataclass_fields__}
        filtered = {k: v for k, v in raw.items() if k in valid_fields}
        return LimiterSettings(**filtered).clamped()
    except Exception:
        return LimiterSettings()


def save_settings(settings: LimiterSettings, path: Path = CONFIG_PATH) -> None:
    settings.clamped()
    path.write_text(
        json.dumps(asdict(settings), indent=2, ensure_ascii=False),
        encoding="utf-8",
    )
