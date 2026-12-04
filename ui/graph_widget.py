"""30 FPS architectural real-time decibel monitor graph with draggable Ceiling & Quiet-Sound Boost lines."""

from __future__ import annotations

from collections import deque
from typing import Deque, Optional, Tuple

from PySide6.QtCore import QPointF, QRectF, Qt, Signal
from PySide6.QtGui import (
    QBrush,
    QColor,
    QFont,
    QLinearGradient,
    QMouseEvent,
    QPainter,
    QPainterPath,
    QPen,
    QWheelEvent,
)
from PySide6.QtWidgets import QSizePolicy, QWidget

MIN_DISPLAY_DB = -62.0
MAX_DISPLAY_DB = 0.0
BOOST_OFF_DB = -60.0
NOISE_GATE_LOW_DB = -58.0
MIN_GAP_DB = 2.0
HISTORY_LEN = 160  # ~5.3 seconds at 30 FPS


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
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing, False)

        rect = self._plot_rect()

        # Flat crisp oscilloscope surface (unified 2px radius)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setPen(QPen(QColor("#242c25"), 1))
        p.setBrush(QColor("#0c0f0d"))
        p.drawRoundedRect(QRectF(0.5, 0.5, self.width() - 1, self.height() - 1), 2, 2)
        p.setRenderHint(QPainter.Antialiasing, False)

        ceil_y = self._db_to_y(self._ceiling_db, rect)
        floor_y = self._db_to_y(self._floor_db, rect)
        boost_on = self._floor_db > BOOST_OFF_DB + 0.1

        # Subtle red tint above ceiling (limiting zone)
        if self._limiter_active and ceil_y > rect.top():
            p.setPen(Qt.NoPen)
            p.setBrush(QColor(217, 93, 74, 15))
            p.drawRect(QRectF(rect.left(), rect.top(), rect.width(), ceil_y - rect.top()))

        # Subtle cyan tint below boost line down to noise gate (upward boost zone)
        if self._limiter_active and boost_on:
            gate_y = self._db_to_y(NOISE_GATE_LOW_DB, rect)
            if gate_y > floor_y:
                p.setPen(Qt.NoPen)
                p.setBrush(QColor(90, 184, 201, 14))
                p.drawRect(QRectF(rect.left(), floor_y, rect.width(), gate_y - floor_y))

        # Horizontal dB grid lines & numeric scale
        scale_font = QFont("Consolas")
        scale_font.setPixelSize(11)
        p.setFont(scale_font)
        scale_h = max(16, p.fontMetrics().height() + 2)
        for db in (0, -10, -20, -30, -40, -50, -60):
            y = self._db_to_y(db, rect)
            p.setPen(QPen(QColor("#1a201b"), 1))
            p.drawLine(QPointF(rect.left(), y), QPointF(rect.right(), y))
            p.setPen(QColor("#697568"))
            p.drawText(
                QRectF(2, y - scale_h / 2.0, self._pad_left - 8, scale_h),
                Qt.AlignRight | Qt.AlignVCenter,
                f"{db}",
            )

        # Smooth antialiased waveform curves (skipped completely when graph is manually off)
        n = len(self._history)
        if self._graph_enabled and n >= 2:
            p.setRenderHint(QPainter.Antialiasing, True)
            dx = rect.width() / (HISTORY_LEN - 1)
            in_cut_path = QPainterPath()
            in_boost_path = QPainterPath()
            out_path = QPainterPath()
            out_fill = QPainterPath()
            gr_fill = QPainterPath()
            boost_fill = QPainterPath()

            first_in, first_out, _ = self._history[0]
            x0 = rect.left()
            y0_in = self._db_to_y(first_in, rect)
            y0_out = self._db_to_y(first_out, rect)

            in_cut_path.moveTo(x0, min(y0_in, y0_out))
            in_boost_path.moveTo(x0, max(y0_in, y0_out))
            out_path.moveTo(x0, y0_out)
            out_fill.moveTo(x0, rect.bottom())
            out_fill.lineTo(x0, y0_out)

            pts_cut_top = [(x0, min(y0_in, y0_out))]
            pts_out = [(x0, y0_out)]
            pts_boost_bot = [(x0, max(y0_in, y0_out))]

            for i in range(1, n):
                in_db, out_db, _ = self._history[i]
                x = rect.left() + i * dx
                y_in = self._db_to_y(in_db, rect)
                y_out = self._db_to_y(out_db, rect)
                y_ct = min(y_in, y_out)
                y_bb = max(y_in, y_out)
                in_cut_path.lineTo(x, y_ct)
                in_boost_path.lineTo(x, y_bb)
                out_path.lineTo(x, y_out)
                out_fill.lineTo(x, y_out)
                pts_cut_top.append((x, y_ct))
                pts_out.append((x, y_out))
                pts_boost_bot.append((x, y_bb))

            out_fill.lineTo(rect.left() + (n - 1) * dx, rect.bottom())
            out_fill.closeSubpath()

            # Red fill where signal was cut (y_in < y_out)
            gr_fill.moveTo(pts_cut_top[0][0], pts_cut_top[0][1])
            for x, yt in pts_cut_top[1:]:
                gr_fill.lineTo(x, yt)
            for x, yo in reversed(pts_out):
                gr_fill.lineTo(x, yo)
            gr_fill.closeSubpath()

            # Cyan fill where quiet signal was boosted (y_out < y_in)
            boost_fill.moveTo(pts_out[0][0], pts_out[0][1])
            for x, yo in pts_out[1:]:
                boost_fill.lineTo(x, yo)
            for x, yb in reversed(pts_boost_bot):
                boost_fill.lineTo(x, yb)
            boost_fill.closeSubpath()

            grad = QLinearGradient(0, rect.top(), 0, rect.bottom())
            grad.setColorAt(0.0, QColor(126, 204, 110, 105))
            grad.setColorAt(0.55, QColor(88, 156, 79, 55))
            grad.setColorAt(1.0, QColor(64, 115, 58, 10))
            p.setPen(Qt.NoPen)
            p.setBrush(QBrush(grad))
            p.drawPath(out_fill)

            p.setBrush(QColor(90, 184, 201, 90))
            p.drawPath(boost_fill)

            p.setBrush(QColor(224, 90, 71, 95))
            p.drawPath(gr_fill)

            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(QColor(90, 184, 201, 145), 1.2))
            p.drawPath(in_boost_path)

            p.setPen(QPen(QColor(235, 104, 83, 175), 1.2))
            p.drawPath(in_cut_path)

            out_color = QColor("#7ecc6e") if self._limiter_active else QColor("#7f8e7e")
            p.setPen(QPen(out_color, 1.8))
            p.drawPath(out_path)
            p.setRenderHint(QPainter.Antialiasing, False)

        # Shared tag font metrics
        tag_font = QFont("Pretendard")
        tag_font.setPixelSize(11)
        tag_font.setWeight(QFont.DemiBold)
        p.setFont(tag_font)
        tag_fm = p.fontMetrics()

        # 1. Draggable Ceiling dashed line & box (warm amber)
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

        # 2. Draggable Quiet-Sound Boost dashed line & box (tactical cyan / muted OFF)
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

        # Draw both tag boxes (unified 2px radius)
        p.setRenderHint(QPainter.Antialiasing, True)
        p.setPen(QPen(ceil_color, 1))
        p.setBrush(QColor(17, 20, 18, 240))
        p.drawRoundedRect(ceil_tag_rect, 2, 2)

        p.setPen(QPen(floor_color, 1))
        p.setBrush(QColor(17, 20, 18, 240))
        p.drawRoundedRect(floor_tag_rect, 2, 2)
        p.setRenderHint(QPainter.Antialiasing, False)

        p.setPen(ceil_color)
        p.drawText(ceil_tag_rect, Qt.AlignCenter, ceil_text)
        p.setPen(floor_color)
        p.drawText(floor_tag_rect, Qt.AlignCenter, floor_text)

        # Clean vector-swatch legend (zero emojis / unicode squares / middle dots)
        legend_font = QFont("Pretendard")
        legend_font.setPixelSize(11)
        p.setFont(legend_font)
        fm = p.fontMetrics()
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
