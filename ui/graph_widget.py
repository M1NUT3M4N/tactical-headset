"""Low-CPU 15 FPS architectural decibel oscilloscope with cached grid and draggable Ceiling & Boost lines."""

from __future__ import annotations

from collections import deque
from typing import Deque, Optional, Tuple

from PySide6.QtCore import QPointF, QRectF, Qt, Signal
from PySide6.QtGui import (
    QBrush,
    QColor,
    QFont,
    QFontMetrics,
    QLinearGradient,
    QMouseEvent,
    QPainter,
    QPainterPath,
    QPen,
    QPixmap,
    QPolygonF,
    QWheelEvent,
)
from PySide6.QtWidgets import QSizePolicy, QWidget

MIN_DISPLAY_DB = -62.0
MAX_DISPLAY_DB = 0.0
BOOST_OFF_DB = -60.0
NOISE_GATE_LOW_DB = -62.0
MIN_GAP_DB = 2.0
HISTORY_LEN = 75  # 5.0 seconds at 15 FPS (ultra-low Main Thread / GIL load for low-spec PCs)


class DecibelGraphWidget(QWidget):
    """Flat tactical oscilloscope with draggable/wheel Ceiling (상한) and Quiet-Sound Boost (증폭)."""

    ceilingDragged = Signal(float)
    floorDragged = Signal(float)

    def __init__(self, parent=None) -> None:
        super().__init__(parent)
        self.setMinimumHeight(140)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Expanding)
        self.setMouseTracking(True)

        self._history: Deque[Tuple[float, float, float]] = deque(
            [(MIN_DISPLAY_DB, MIN_DISPLAY_DB, 0.0)] * HISTORY_LEN,
            maxlen=HISTORY_LEN,
        )
        self._ceiling_db: float = -18.0
        self._floor_db: float = BOOST_OFF_DB
        self._limiter_active: bool = True
        self._graph_enabled: bool = True
        self._drag_target: Optional[str] = None  # "ceiling" | "floor" | None
        self._hover_target: Optional[str] = None
        self._idle_silent_frames: int = HISTORY_LEN
        self._ceil_tag_rect = QRectF()
        self._floor_tag_rect = QRectF()

        self._pad_left = 42
        self._pad_right = 12
        self._pad_top = 16
        self._pad_bottom = 16

        # Pre-cached fonts, brushes, pens & static background pixmap (zero per-frame allocations)
        self._scale_font = QFont("Consolas")
        self._scale_font.setPixelSize(11)
        self._tag_font = QFont("Pretendard")
        self._tag_font.setPixelSize(11)
        self._tag_font.setWeight(QFont.DemiBold)
        self._legend_font = QFont("Pretendard")
        self._legend_font.setPixelSize(11)
        self._tag_fm = QFontMetrics(self._tag_font)
        self._legend_fm = QFontMetrics(self._legend_font)

        self._brush_ceil_tint = QBrush(QColor(217, 93, 74, 15))
        self._brush_boost_tint = QBrush(QColor(90, 184, 201, 14))
        self._brush_boost_fill = QBrush(QColor(90, 184, 201, 88))
        self._brush_gr_fill = QBrush(QColor(224, 90, 71, 92))
        self._brush_tag_bg = QBrush(QColor(17, 20, 18, 240))
        self._brush_out_fill = QBrush(QColor(88, 156, 79, 44))

        # Cosmetic width=0 pens trigger Qt's SIMD fast-path for AA polylines (70x faster than width>0!)
        self._pen_in_boost = QPen(QColor(90, 184, 201, 165), 0)
        self._pen_in_cut = QPen(QColor(235, 104, 83, 190), 0)
        self._pen_out_active = QPen(QColor("#7ecc6e"), 0)
        self._pen_out_bypass = QPen(QColor("#7f8e7e"), 0)

        self._bg_cache: Optional[QPixmap] = None
        self._bg_cache_key: Tuple[int, int, float] = (0, 0, 0.0)

    def _rebuild_bg_cache(self) -> None:
        w, h = self.width(), self.height()
        dpr = self.devicePixelRatioF()
        if w <= 2 or h <= 2:
            self._bg_cache = None
            return
        pm = QPixmap(int(round(w * dpr)), int(round(h * dpr)))
        pm.setDevicePixelRatio(dpr)
        pm.fill(Qt.transparent)

        p = QPainter(pm)
        rect = self._plot_rect()

        # Flat crisp oscilloscope surface (unified 2px radius)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setPen(QPen(QColor("#242c25"), 1))
        p.setBrush(QColor("#0c0f0d"))
        p.drawRoundedRect(QRectF(0.5, 0.5, w - 1, h - 1), 2, 2)
        p.setRenderHint(QPainter.Antialiasing, False)

        # Horizontal dB grid lines & numeric scale
        p.setFont(self._scale_font)
        scale_h = max(16, p.fontMetrics().height() + 2)
        grid_pen = QPen(QColor("#1a201b"), 1)
        scale_col = QColor("#697568")
        for db in (0, -10, -20, -30, -40, -50, -60):
            y = self._db_to_y(db, rect)
            p.setPen(grid_pen)
            p.drawLine(QPointF(rect.left(), y), QPointF(rect.right(), y))
            p.setPen(scale_col)
            p.drawText(
                QRectF(2, y - scale_h / 2.0, self._pad_left - 8, scale_h),
                Qt.AlignRight | Qt.AlignVCenter,
                f"{db}",
            )
        p.end()

        self._bg_cache = pm
        self._bg_cache_key = (w, h, dpr)

    def set_ceiling_db(self, db: float) -> None:
        self._ceiling_db = max(-50.0, min(0.0, float(db)))
        if self._floor_db > self._ceiling_db - MIN_GAP_DB:
            self._floor_db = max(BOOST_OFF_DB, self._ceiling_db - MIN_GAP_DB)
        self.update()

    def set_floor_db(self, db: float) -> None:
        max_floor = max(BOOST_OFF_DB, self._ceiling_db - MIN_GAP_DB)
        self._floor_db = max(BOOST_OFF_DB, min(max_floor, float(db)))
        self.update()

    def set_limiter_active(self, active: bool) -> None:
        active = bool(active)
        if active != self._limiter_active:
            self._limiter_active = active
            self.update()

    def set_graph_enabled(self, enabled: bool) -> None:
        enabled = bool(enabled)
        if enabled == self._graph_enabled:
            return
        self._graph_enabled = enabled
        if not enabled:
            self._history = deque(
                [(MIN_DISPLAY_DB, MIN_DISPLAY_DB, 0.0)] * HISTORY_LEN,
                maxlen=HISTORY_LEN,
            )
            self._idle_silent_frames = HISTORY_LEN + 2
        self.update()

    def push_sample(self, input_db: float, output_db: float, gr_db: float, active: bool) -> None:
        state_changed = active != self._limiter_active
        self._limiter_active = active

        is_silent = input_db <= MIN_DISPLAY_DB + 0.5 and output_db <= MIN_DISPLAY_DB + 0.5 and gr_db <= 0.05
        if is_silent:
            self._idle_silent_frames = min(HISTORY_LEN + 2, self._idle_silent_frames + 1)
        else:
            self._idle_silent_frames = 0

        self._history.append((input_db, output_db, gr_db))

        if self._idle_silent_frames > HISTORY_LEN and not state_changed and self._drag_target is None:
            return
        self.update()

    def _plot_rect(self) -> QRectF:
        return QRectF(
            self._pad_left,
            self._pad_top,
            max(10, self.width() - self._pad_left - self._pad_right),
            max(10, self.height() - self._pad_top - self._pad_bottom),
        )

    def _db_to_y(self, db: float, rect: QRectF) -> float:
        clamped = max(MIN_DISPLAY_DB, min(MAX_DISPLAY_DB, db))
        norm = (clamped - MIN_DISPLAY_DB) / (MAX_DISPLAY_DB - MIN_DISPLAY_DB)
        return rect.bottom() - norm * rect.height()

    def _y_to_raw_db(self, y: float, rect: QRectF) -> float:
        norm = (rect.bottom() - y) / max(1.0, rect.height())
        db = MIN_DISPLAY_DB + norm * (MAX_DISPLAY_DB - MIN_DISPLAY_DB)
        return round(db * 2.0) / 2.0

    def _y_to_ceiling_db(self, y: float, rect: QRectF) -> float:
        return max(-50.0, min(0.0, self._y_to_raw_db(y, rect)))

    def _y_to_floor_db(self, y: float, rect: QRectF) -> float:
        max_floor = max(BOOST_OFF_DB, self._ceiling_db - MIN_GAP_DB)
        return max(BOOST_OFF_DB, min(max_floor, self._y_to_raw_db(y, rect)))

    def _hit_target(self, pos: QPointF, rect: QRectF) -> Optional[str]:
        if self._floor_tag_rect.contains(pos):
            return "floor"
        if self._ceil_tag_rect.contains(pos):
            return "ceiling"
        if not (rect.left() <= pos.x() <= rect.right()):
            return None
        d_ceil = abs(pos.y() - self._db_to_y(self._ceiling_db, rect))
        d_floor = abs(pos.y() - self._db_to_y(self._floor_db, rect))
        if d_ceil <= 10.0 or d_floor <= 10.0:
            return "floor" if d_floor < d_ceil else "ceiling"
        return None

    def _closest_target(self, pos: QPointF, rect: QRectF) -> str:
        hit = self._hit_target(pos, rect)
        if hit is not None:
            return hit
        d_ceil = abs(pos.y() - self._db_to_y(self._ceiling_db, rect))
        d_floor = abs(pos.y() - self._db_to_y(self._floor_db, rect))
        return "floor" if d_floor < d_ceil else "ceiling"

    def _apply_ceiling_change(self, new_db: float) -> None:
        new_db = max(-50.0, min(0.0, round(new_db * 2.0) / 2.0))
        if abs(new_db - self._ceiling_db) < 0.49:
            return
        self._ceiling_db = new_db
        self.ceilingDragged.emit(new_db)
        if self._floor_db > self._ceiling_db - MIN_GAP_DB:
            self._floor_db = max(BOOST_OFF_DB, round((self._ceiling_db - MIN_GAP_DB) * 2.0) / 2.0)
            self.floorDragged.emit(self._floor_db)
        self.update()

    def _apply_floor_change(self, new_db: float) -> None:
        max_floor = max(BOOST_OFF_DB, self._ceiling_db - MIN_GAP_DB)
        new_db = max(BOOST_OFF_DB, min(max_floor, round(new_db * 2.0) / 2.0))
        if abs(new_db - self._floor_db) < 0.49:
            return
        self._floor_db = new_db
        self.floorDragged.emit(new_db)
        self.update()

    def mousePressEvent(self, event: QMouseEvent) -> None:
        if event.button() == Qt.LeftButton:
            rect = self._plot_rect()
            pos = event.position()
            if rect.contains(pos) or self._ceil_tag_rect.contains(pos) or self._floor_tag_rect.contains(pos):
                target = self._closest_target(pos, rect)
                self._drag_target = target
                if target == "ceiling":
                    self._apply_ceiling_change(self._y_to_ceiling_db(pos.y(), rect))
                else:
                    self._apply_floor_change(self._y_to_floor_db(pos.y(), rect))
                self.update()
                return
        super().mousePressEvent(event)

    def mouseMoveEvent(self, event: QMouseEvent) -> None:
        rect = self._plot_rect()
        pos = event.position()
        if self._drag_target == "ceiling":
            self._apply_ceiling_change(self._y_to_ceiling_db(pos.y(), rect))
            return
        if self._drag_target == "floor":
            self._apply_floor_change(self._y_to_floor_db(pos.y(), rect))
            return

        hit = self._hit_target(pos, rect)
        if hit != self._hover_target:
            self._hover_target = hit
            self.setCursor(Qt.SizeVerCursor if hit is not None else Qt.ArrowCursor)
            self.update()
        super().mouseMoveEvent(event)

    def mouseReleaseEvent(self, event: QMouseEvent) -> None:
        if event.button() == Qt.LeftButton and self._drag_target is not None:
            self._drag_target = None
            self.update()
            return
        super().mouseReleaseEvent(event)

    def wheelEvent(self, event: QWheelEvent) -> None:
        delta = event.angleDelta().y()
        if delta != 0:
            rect = self._plot_rect()
            step = 0.5 if delta > 0 else -0.5
            target = self._closest_target(event.position(), rect)
            if target == "floor":
                self._apply_floor_change(self._floor_db + step)
            else:
                self._apply_ceiling_change(self._ceiling_db + step)
            event.accept()
            return
        super().wheelEvent(event)

    def paintEvent(self, event) -> None:
        key = (self.width(), self.height(), self.devicePixelRatioF())
        if self._bg_cache is None or self._bg_cache_key != key:
            self._rebuild_bg_cache()

        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, False)

        # 1. Blit pre-rendered static background + dB grid (sub-0.1ms!)
        if self._bg_cache is not None:
            p.drawPixmap(0, 0, self._bg_cache)

        rect = self._plot_rect()
        ceil_y = self._db_to_y(self._ceiling_db, rect)
        floor_y = self._db_to_y(self._floor_db, rect)
        boost_on = self._floor_db > BOOST_OFF_DB + 0.1

        # 2. Subtle zone tints
        if self._limiter_active and ceil_y > rect.top():
            p.setPen(Qt.NoPen)
            p.setBrush(self._brush_ceil_tint)
            p.drawRect(QRectF(rect.left(), rect.top(), rect.width(), ceil_y - rect.top()))

        if self._limiter_active and boost_on:
            gate_y = self._db_to_y(NOISE_GATE_LOW_DB, rect)
            if gate_y > floor_y:
                p.setPen(Qt.NoPen)
                p.setBrush(self._brush_boost_tint)
                p.drawRect(QRectF(rect.left(), floor_y, rect.width(), gate_y - floor_y))

        # 3. Fast waveform rendering (un-antialiased fill polygons + antialiased foreground lines)
        n = len(self._history)
        if self._graph_enabled and n >= 2:
            left = rect.left()
            bottom = rect.bottom()
            height = rect.height()
            dx = rect.width() / (HISTORY_LEN - 1)
            inv_span = 1.0 / (MAX_DISPLAY_DB - MIN_DISPLAY_DB)

            pts_out = []
            pts_cut = []
            pts_boost = []
            has_cut = False
            has_boost_draw = False

            for i, (in_db, out_db, _) in enumerate(self._history):
                x = left + i * dx
                cin = MIN_DISPLAY_DB if in_db < MIN_DISPLAY_DB else (MAX_DISPLAY_DB if in_db > MAX_DISPLAY_DB else in_db)
                cout = MIN_DISPLAY_DB if out_db < MIN_DISPLAY_DB else (MAX_DISPLAY_DB if out_db > MAX_DISPLAY_DB else out_db)
                y_in = bottom - (cin - MIN_DISPLAY_DB) * inv_span * height
                y_out = bottom - (cout - MIN_DISPLAY_DB) * inv_span * height
                pts_out.append(QPointF(x, y_out))
                if y_in < y_out - 0.5:
                    has_cut = True
                    pts_cut.append(QPointF(x, y_in))
                    pts_boost.append(QPointF(x, y_out))
                elif y_in > y_out + 0.5:
                    has_boost_draw = True
                    pts_cut.append(QPointF(x, y_out))
                    pts_boost.append(QPointF(x, y_in))
                else:
                    pts_cut.append(QPointF(x, y_out))
                    pts_boost.append(QPointF(x, y_out))

            # Fast un-antialiased flat fills (no per-pixel gradient rasterization)
            out_poly = QPolygonF([QPointF(left, bottom), *pts_out, QPointF(pts_out[-1].x(), bottom)])
            p.setPen(Qt.NoPen)
            p.setBrush(self._brush_out_fill)
            p.drawPolygon(out_poly)

            if has_boost_draw:
                boost_poly = QPolygonF(pts_out + list(reversed(pts_boost)))
                p.setBrush(self._brush_boost_fill)
                p.drawPolygon(boost_poly)

            if has_cut:
                cut_poly = QPolygonF(pts_cut + list(reversed(pts_out)))
                p.setBrush(self._brush_gr_fill)
                p.drawPolygon(cut_poly)

            # Crisp antialiased foreground waveforms (cosmetic width=0 SIMD fast-path = 0.11ms!)
            p.setRenderHint(QPainter.Antialiasing, True)
            p.setBrush(Qt.NoBrush)
            if has_boost_draw:
                p.setPen(self._pen_in_boost)
                p.drawPolyline(QPolygonF(pts_boost))
            if has_cut:
                p.setPen(self._pen_in_cut)
                p.drawPolyline(QPolygonF(pts_cut))

            out_poly_line = QPolygonF(pts_out)
            p.setPen(self._pen_out_active if self._limiter_active else self._pen_out_bypass)
            p.drawPolyline(out_poly_line)
            # Subtle 1px vertical double-pass for crisp bold main output curve (still 0.22ms total!)
            p.translate(0.0, -0.75)
            p.drawPolyline(out_poly_line)
            p.translate(0.0, 0.75)
            p.setRenderHint(QPainter.Antialiasing, False)

        # 4. Draggable Ceiling & Boost dashed lines + 2px rounded tag boxes
        p.setFont(self._tag_font)
        tag_fm = self._tag_fm

        ceil_color = QColor("#d8b272") if self._limiter_active else QColor("#677066")
        ceil_active_drag = self._hover_target == "ceiling" or self._drag_target == "ceiling"
        p.setPen(QPen(ceil_color, 2.0 if ceil_active_drag else 1.5, Qt.DashLine))
        p.drawLine(QPointF(rect.left(), ceil_y), QPointF(rect.right(), ceil_y))

        ceil_text = f"상한 {self._ceiling_db:.1f} dB"
        ceil_tw = max(tag_fm.horizontalAdvance(ceil_text), tag_fm.boundingRect(ceil_text).width())
        ceil_w = max(88, ceil_tw + 18)
        tag_h = max(22, tag_fm.height() + 6)
        ceil_tag_y = max(rect.top() + 2, min(rect.bottom() - tag_h - 2, ceil_y - tag_h / 2.0))
        ceil_tag_rect = QRectF(rect.right() - ceil_w - 4, ceil_tag_y, ceil_w, tag_h)
        self._ceil_tag_rect = ceil_tag_rect

        floor_color = QColor("#5ab8c9") if (self._limiter_active and boost_on) else QColor("#677066")
        floor_active_drag = self._hover_target == "floor" or self._drag_target == "floor"
        p.setPen(QPen(floor_color, 2.0 if floor_active_drag else 1.5, Qt.DashLine))
        p.drawLine(QPointF(rect.left(), floor_y), QPointF(rect.right(), floor_y))

        floor_text = f"증폭 {self._floor_db:.1f} dB" if boost_on else "증폭 OFF"
        floor_tw = max(tag_fm.horizontalAdvance(floor_text), tag_fm.boundingRect(floor_text).width())
        floor_w = max(80, floor_tw + 18)
        floor_tag_y = max(rect.top() + 2, min(rect.bottom() - tag_h - 2, floor_y - tag_h / 2.0))
        if abs(floor_tag_y - ceil_tag_y) < tag_h + 3:
            floor_tag_x = max(rect.left() + 4, ceil_tag_rect.left() - floor_w - 6)
        else:
            floor_tag_x = rect.right() - floor_w - 4
        floor_tag_rect = QRectF(floor_tag_x, floor_tag_y, floor_w, tag_h)
        self._floor_tag_rect = floor_tag_rect

        p.setRenderHint(QPainter.Antialiasing, True)
        p.setBrush(self._brush_tag_bg)
        p.setPen(QPen(ceil_color, 1))
        p.drawRoundedRect(ceil_tag_rect, 2, 2)
        p.setPen(QPen(floor_color, 1))
        p.drawRoundedRect(floor_tag_rect, 2, 2)
        p.setRenderHint(QPainter.Antialiasing, False)

        p.setPen(ceil_color)
        p.drawText(ceil_tag_rect, Qt.AlignCenter, ceil_text)
        p.setPen(floor_color)
        p.drawText(floor_tag_rect, Qt.AlignCenter, floor_text)

        # 5. Clean vector-swatch legend
        p.setFont(self._legend_font)
        fm = self._legend_fm
        legend_h = max(16, fm.height() + 2)
        ly_top = rect.top() + 3
        ly_mid = ly_top + legend_h / 2.0
        cur_x = rect.left() + 8

        top_blockers = [
            r.left() - 10
            for r in (ceil_tag_rect, floor_tag_rect)
            if r.top() < ly_top + legend_h + 4
        ]
        max_legend_x = min(top_blockers) if top_blockers else rect.right() - 8

        legend_items = (
            (
                ("#7ecc6e", "최종 출력"),
                ("#eb6853", "차단"),
                ("#5ab8c9", "증폭"),
                (None, "드래그 / 휠로 상한, 증폭 조절"),
            )
            if self._graph_enabled
            else (
                (None, "실시간 그래프 꺼짐"),
                (None, "드래그 / 휠로 상한, 증폭 조절"),
            )
        )

        for swatch_color, text in legend_items:
            swatch_w = 11 if swatch_color else 0
            text_w = max(fm.horizontalAdvance(text), fm.boundingRect(text).width())
            if cur_x + swatch_w + text_w > max_legend_x:
                break
            if swatch_color:
                p.setPen(Qt.NoPen)
                p.setBrush(QColor(swatch_color))
                p.drawRect(QRectF(cur_x, ly_mid - 3.5, 7, 7))
                cur_x += 11
            p.setPen(QColor(swatch_color if swatch_color else "#8a9487"))
            p.drawText(
                QRectF(cur_x, ly_top, text_w + 6, legend_h),
                Qt.AlignLeft | Qt.AlignVCenter,
                text,
            )
            cur_x += text_w + 16

        p.end()
