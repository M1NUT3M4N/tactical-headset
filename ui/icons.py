"""Crisp vector SVG icon renderer (zero emojis, sharp at all DPI scales)."""

from __future__ import annotations

from PySide6.QtCore import QByteArray, QRectF, Qt
from PySide6.QtGui import QIcon, QPainter, QPixmap
from PySide6.QtSvg import QSvgRenderer

_SVGS = {
    "headset": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M4 13v-1a8 8 0 0 1 16 0v1"/>
          <rect x="3" y="13" width="4" height="6" rx="1"/>
          <rect x="17" y="13" width="4" height="6" rx="1"/>
          <path d="M19 19v1a2 2 0 0 1-2 2h-4"/>
        </svg>
    """,
    "pin": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M12 17v5"/>
          <path d="M9 11V5l-1-2h8l-1 2v6l3 3v2H6v-2l3-3z"/>
        </svg>
    """,
    "power": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="2.0" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M12 3v8"/>
          <path d="M17.66 6.34a8 8 0 1 1-11.32 0"/>
        </svg>
    """,
    "refresh": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M20 11a8 8 0 0 0-14.9-3"/>
          <path d="M4 4v4h4"/>
          <path d="M4 13a8 8 0 0 0 14.9 3"/>
          <path d="M20 20v-4h-4"/>
        </svg>
    """,
    "sliders": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M4 21v-7"/><path d="M4 10V3"/>
          <path d="M12 21v-9"/><path d="M12 8V3"/>
          <path d="M20 21v-5"/><path d="M20 12V3"/>
          <path d="M2 14h4"/><path d="M10 8h4"/><path d="M18 16h4"/>
        </svg>
    """,
    "alert": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M12 3L2 20h20L12 3z"/>
          <path d="M12 9v5"/>
          <path d="M12 17h.01"/>
        </svg>
    """,
    "help": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <circle cx="12" cy="12" r="9"/>
          <path d="M9.5 9.2a2.6 2.6 0 0 1 5 1c0 1.6-2.5 2-2.5 3.3"/>
          <path d="M12 17.2h.01"/>
        </svg>
    """,
    "wave": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M2 12h4l2.5-7 4 14 2.5-7h7"/>
        </svg>
    """,
    "wave_off": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M2 12h4l1.4-4"/>
          <path d="M12.5 19l2.5-7h7"/>
          <path d="M3 3l18 18"/>
        </svg>
    """,
    "notch": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M2 7h6l4 11 4-11h6"/>
          <path d="M12 3v3"/>
        </svg>
    """,
    "notch_off": """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"
             stroke="{color}" stroke-width="1.8" stroke-linecap="square" stroke-linejoin="miter">
          <path d="M2 7h5"/>
          <path d="M16 7h6"/>
          <path d="M3 3l18 18"/>
        </svg>
    """,
}


def render_svg_pixmap(name: str, color: str = "#d6dcd1", size: int = 16, dpr: float = 2.0) -> QPixmap:
    svg_xml = _SVGS[name].format(color=color).strip().encode("utf-8")
    renderer = QSvgRenderer(QByteArray(svg_xml))
    px = max(1, int(round(size * dpr)))
    pm = QPixmap(px, px)
    pm.fill(Qt.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.Antialiasing, True)
    renderer.render(p, QRectF(0, 0, px, px))
    p.end()
    pm.setDevicePixelRatio(dpr)
    return pm


def render_svg_icon(name: str, color: str = "#d6dcd1", size: int = 16) -> QIcon:
    return QIcon(render_svg_pixmap(name, color=color, size=size, dpr=2.0))
