"""Main PySide6 window for Tactical Headset v0.16."""

from __future__ import annotations

import os
from pathlib import Path
import sys
import webbrowser

from PySide6.QtCore import QEvent, QPoint, QSize, Qt, QTimer, Signal
from PySide6.QtGui import QCloseEvent, QColor, QFontDatabase, QIcon, QPalette, QPixmap
from PySide6.QtWidgets import (
    QComboBox,
    QFrame,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QSlider,
    QToolTip,
    QVBoxLayout,
    QWidget,
)

from config import LimiterSettings, load_settings, save_settings
from dsp_limiter import LimiterEngine
from ui.graph_widget import DecibelGraphWidget
from ui.icons import render_svg_icon, render_svg_pixmap
from ui.styles import APP_STYLESHEET


def _get_resource_root() -> Path:
    if getattr(sys, "frozen", False) and hasattr(sys, "_MEIPASS"):
        return Path(sys._MEIPASS)
    return Path(__file__).resolve().parent.parent


ASSETS_DIR = _get_resource_root() / "assets"
FONTS_DIR = ASSETS_DIR / "fonts"
ICON_ICO_PATH = ASSETS_DIR / "tactical_headset.ico"
ICON_PNG_PATH = ASSETS_DIR / "tactical_headset.png"


def load_bundled_fonts() -> None:
    """Register bundled Pretendard static weights with Qt's font database."""
    if not FONTS_DIR.exists():
        return
    for name in (
        "Pretendard-Regular.ttf",
        "Pretendard-Medium.ttf",
        "Pretendard-SemiBold.ttf",
        "Pretendard-Bold.ttf",
    ):
        fp = FONTS_DIR / name
        if fp.exists():
            QFontDatabase.addApplicationFont(str(fp))


def load_headset_icon() -> QIcon:
    if ICON_ICO_PATH.exists():
        return QIcon(str(ICON_ICO_PATH))
    if ICON_PNG_PATH.exists():
        return QIcon(str(ICON_PNG_PATH))
    return QIcon()


def _make_divider() -> QFrame:
    line = QFrame()
    line.setObjectName("Divider")
    line.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
    return line


class ElidedLabel(QLabel):
    """Single-line QLabel that elides overflowing text cleanly and skips redundant layout work."""

    def __init__(
        self,
        text: str = "",
        parent: QWidget | None = None,
        *,
        shrinkable: bool = False,
        min_width: int = 40,
    ) -> None:
        super().__init__(text, parent)
        self._full_text = text
        self._shrinkable = shrinkable
        self._min_width = min_width
        if shrinkable:
            self.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Fixed)
        else:
            self.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Fixed)

    def setText(self, text: str) -> None:  # noqa: N802
        if text == self._full_text:
            return
        self._full_text = text
        self._update_elided()
        if self._shrinkable:
            self.updateGeometry()

    def resizeEvent(self, event) -> None:  # noqa: N802
        super().resizeEvent(event)
        self._update_elided()

    def sizeHint(self) -> QSize:  # noqa: N802
        base = super().sizeHint()
        fm = self.fontMetrics()
        h = max(base.height(), fm.height() + 4)
        if self._shrinkable:
            pad_w = self.width() - self.contentsRect().width() if self.width() > 0 else 8
            raw_w = max(fm.horizontalAdvance(self._full_text), fm.boundingRect(self._full_text).width())
            text_w = raw_w + max(0, pad_w) + 10
            max_w = self.maximumWidth()
            if max_w < 16777215:
                text_w = min(text_w, max_w)
            return QSize(max(self._min_width, text_w), h)
        return QSize(base.width(), h)

    def minimumSizeHint(self) -> QSize:  # noqa: N802
        base = super().minimumSizeHint()
        h = max(base.height(), self.fontMetrics().height() + 4)
        return QSize(min(self._min_width, base.width()) if self._shrinkable else self._min_width, h)

    def _update_elided(self) -> None:
        avail = self.contentsRect().width()
        if avail <= 0:
            elided = self._full_text
        else:
            elided = self.fontMetrics().elidedText(self._full_text, Qt.ElideRight, avail)
        if elided != super().text():
            super().setText(elided)
        if elided != self._full_text:
            self.setToolTip(self._full_text)
        elif self.toolTip() == self._full_text:
            self.setToolTip("")


class OutputDeviceCombo(QComboBox):
    """Flat header output selector that refreshes live active playback devices on click."""

    popupOpening = Signal()

    def showPopup(self) -> None:  # noqa: N802
        self.popupOpening.emit()
        super().showPopup()


class MainWindow(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.setWindowTitle("Tactical Headset v0.16")
        self.setMinimumSize(620, 415)
        self.resize(780, 490)

        chevron_path = (ASSETS_DIR / "chevron_down.svg").as_posix()
        self.setStyleSheet(APP_STYLESHEET.replace("__CHEVRON_DOWN_SVG__", chevron_path))
        self.setWindowIcon(load_headset_icon())

        self._settings: LimiterSettings = load_settings()
        self._engine = LimiterEngine(self._settings)
        self._updating_ui = False
        self._status_state: str = "idle"
        self._tick_counter: int = 0
        self._applied_buffer_ms: int = int(self._settings.buffer_ms)
        self._scan_in_progress: bool = False
        self._last_auto_device_name: str = ""

        self._col_status_idle = "color: #8f9a8c; font-weight: 500; background: transparent;"
        self._col_status_lim = "color: #e26d5a; font-weight: 600; background: transparent;"
        self._col_status_boost = "color: #5ab8c9; font-weight: 600; background: transparent;"
        self._col_status_notch = "color: #d8b272; font-weight: 600; background: transparent;"

        # Pre-rendered vector SVG icons
        self._ico_power_on = render_svg_icon("power", "#9be390", 15)
        self._ico_power_off = render_svg_icon("power", "#f2a99d", 15)
        self._ico_pin_off = render_svg_icon("pin", "#9fa89c", 14)
        self._ico_pin_on = render_svg_icon("pin", "#d8b272", 14)
        self._ico_wave_on = render_svg_icon("wave", "#d8b272", 15)
        self._ico_wave_off = render_svg_icon("wave_off", "#859082", 15)
        self._ico_refresh = render_svg_icon("refresh", "#c5cdc2", 14)
        self._ico_sliders = render_svg_icon("sliders", "#c5cdc2", 14)
        self._ico_help = render_svg_icon("help", "#95a092", 15)

        self._save_timer = QTimer(self)
        self._save_timer.setSingleShot(True)
        self._save_timer.setInterval(350)
        self._save_timer.timeout.connect(self._persist_settings)

        # 15 FPS ultra-low-CPU telemetry timer (manual ON/OFF only; stays live while gaming)
        self._ui_timer = QTimer(self)
        self._ui_timer.setInterval(66)
        self._ui_timer.timeout.connect(self._on_telemetry_tick)

        # Manual one-shot buffer jitter scan timer (2.5s)
        self._scan_timer = QTimer(self)
        self._scan_timer.setSingleShot(True)
        self._scan_timer.setInterval(2500)
        self._scan_timer.timeout.connect(self._on_buffer_scan_finished)

        self._build_ui()
        self._sync_ui_from_settings()
        self._apply_graph_mode(self._settings.graph_enabled)
        self._apply_always_on_top(self._settings.always_on_top)
        self._engine.start()

        # One-shot status sync after DSP init so headset name & driver banner update even if graph starts OFF
        QTimer.singleShot(500, self._sync_static_status_once)
        QTimer.singleShot(1400, self._sync_static_status_once)

    # ------------------------------------------------------------------
    # Flat Architectural Layout (Zero Nested Cards, Hairline Dividers)
    # ------------------------------------------------------------------
    def _build_ui(self) -> None:
        self._scroll_area = QScrollArea(self)
        self._scroll_area.setObjectName("MainScroll")
        self._scroll_area.setWidgetResizable(True)
        self._scroll_area.setFrameShape(QFrame.NoFrame)
        self._scroll_area.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self._scroll_area.setVerticalScrollBarPolicy(Qt.ScrollBarAsNeeded)
        self.setCentralWidget(self._scroll_area)

        central = QWidget()
        self._scroll_area.setWidget(central)
        root = QVBoxLayout(central)
        root.setContentsMargins(18, 16, 18, 16)
        root.setSpacing(14)

        # 1. Flat Header Row
        h_lay = QHBoxLayout()
        h_lay.setContentsMargins(0, 0, 0, 0)
        h_lay.setSpacing(10)

        if ICON_PNG_PATH.exists():
            lbl_icon = QLabel()
            lbl_icon.setStyleSheet("background: transparent;")
            pm = QPixmap(str(ICON_PNG_PATH)).scaled(
                34, 34, Qt.KeepAspectRatio, Qt.SmoothTransformation
            )
            lbl_icon.setPixmap(pm)
            lbl_icon.setFixedSize(34, 34)
            h_lay.addWidget(lbl_icon)

        title_col = QVBoxLayout()
        title_col.setSpacing(1)
        title_top = QHBoxLayout()
        title_top.setSpacing(7)
        lbl_title = QLabel("TACTICAL HEADSET")
        lbl_title.setObjectName("TitleLabel")
        lbl_ver = QLabel("v0.16")
        lbl_ver.setObjectName("VersionLabel")
        title_top.addWidget(lbl_title)
        title_top.addWidget(lbl_ver, alignment=Qt.AlignBottom)
        title_top.addStretch(1)

        lbl_sub = QLabel("Active Hearing Defender")
        lbl_sub.setObjectName("SubtitleLabel")
        title_col.addLayout(title_top)
        title_col.addWidget(lbl_sub)
        h_lay.addLayout(title_col)

        h_lay.addStretch(1)

        # Flat SVG Headset + Output Device Selector (Auto or direct physical output selection)
        dev_row = QHBoxLayout()
        dev_row.setSpacing(6)
        lbl_dev_ico = QLabel()
        lbl_dev_ico.setStyleSheet("background: transparent;")
        lbl_dev_ico.setPixmap(render_svg_pixmap("headset", "#9fa89c", 15))
        lbl_dev_ico.setFixedSize(16, 16)
        self.combo_device = OutputDeviceCombo()
        self.combo_device.setObjectName("DeviceCombo")
        self.combo_device.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.combo_device.setMinimumContentsLength(22)
        self.combo_device.setMinimumWidth(180)
        self.combo_device.setMaximumWidth(295)
        self.combo_device.setFixedHeight(28)
        self.combo_device.setCursor(Qt.PointingHandCursor)
        self.combo_device.setToolTip("출력 장치 선택 (소리가 안 들리면 실제 헤드셋/스피커를 직접 선택하세요)")
        self.combo_device.popupOpening.connect(self._refresh_output_device_list)
        self.combo_device.currentIndexChanged.connect(self._on_output_device_selected)
        dev_row.addWidget(lbl_dev_ico)
        dev_row.addWidget(self.combo_device)
        h_lay.addLayout(dev_row)

        h_lay.addSpacing(8)

        self.btn_graph = QPushButton("")
        self.btn_graph.setObjectName("IconBtn")
        self.btn_graph.setFixedSize(28, 28)
        self.btn_graph.setIcon(self._ico_wave_on)
        self.btn_graph.setIconSize(QSize(15, 15))
        self.btn_graph.setToolTip("실시간 그래프 끄기 (게임 성능 최적화)")
        self.btn_graph.setCheckable(True)
        self.btn_graph.setCursor(Qt.PointingHandCursor)
        self.btn_graph.toggled.connect(self._on_graph_toggled)
        h_lay.addWidget(self.btn_graph)

        self.btn_pin = QPushButton("")
        self.btn_pin.setObjectName("IconBtn")
        self.btn_pin.setFixedSize(28, 28)
        self.btn_pin.setIcon(self._ico_pin_off)
        self.btn_pin.setIconSize(QSize(14, 14))
        self.btn_pin.setToolTip("항상 위 고정")
        self.btn_pin.setCheckable(True)
        self.btn_pin.setCursor(Qt.PointingHandCursor)
        self.btn_pin.toggled.connect(self._on_pin_toggled)
        h_lay.addWidget(self.btn_pin)

        self.btn_power = QPushButton("")
        self.btn_power.setObjectName("PowerBtn")
        self.btn_power.setFixedSize(30, 28)
        self.btn_power.setIcon(self._ico_power_on)
        self.btn_power.setIconSize(QSize(15, 15))
        self.btn_power.setToolTip("보호 켜짐 (클릭하여 바이패스)")
        self.btn_power.setProperty("active", True)
        self.btn_power.setCursor(Qt.PointingHandCursor)
        self.btn_power.clicked.connect(self._on_toggle_power)
        h_lay.addWidget(self.btn_power)

        root.addLayout(h_lay)
        root.addWidget(_make_divider())

        # 1.5 Conditional VB-CABLE Setup Banner (hidden whenever VB-CABLE is installed)
        self.banner_vbcable = QFrame()
        self.banner_vbcable.setObjectName("MissingDriverBanner")
        self.banner_vbcable.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        b_lay = QHBoxLayout(self.banner_vbcable)
        b_lay.setContentsMargins(10, 7, 10, 7)
        b_lay.setSpacing(8)

        lbl_alert_ico = QLabel()
        lbl_alert_ico.setStyleSheet("background: transparent;")
        lbl_alert_ico.setPixmap(render_svg_pixmap("alert", "#d8b272", 15))
        lbl_alert_ico.setFixedSize(16, 16)
        b_lay.addWidget(lbl_alert_ico)

        lbl_banner = ElidedLabel("브릭월 DSP 구동을 위해 공식 무료 드라이버(VB-CABLE) 1회 설치가 필요합니다.")
        lbl_banner.setStyleSheet("color: #f0dfb8; font-weight: 500; background: transparent;")
        b_lay.addWidget(lbl_banner, stretch=1)

        btn_dl_vbc = QPushButton("VB-CABLE 공식 다운로드")
        btn_dl_vbc.setObjectName("BannerActionBtn")
        btn_dl_vbc.setCursor(Qt.PointingHandCursor)
        btn_dl_vbc.clicked.connect(lambda: webbrowser.open("https://vb-audio.com/Cable/"))
        b_lay.addWidget(btn_dl_vbc)

        btn_retry_vbc = QPushButton("설치 후 다시 감지")
        btn_retry_vbc.setObjectName("SmallBtn")
        btn_retry_vbc.setIcon(self._ico_refresh)
        btn_retry_vbc.setIconSize(QSize(12, 12))
        btn_retry_vbc.setCursor(Qt.PointingHandCursor)
        btn_retry_vbc.clicked.connect(self._on_retry_device_setup)
        b_lay.addWidget(btn_retry_vbc)

        self.banner_vbcable.setVisible(False)
        root.addWidget(self.banner_vbcable)

        # 2. Full-Width Oscilloscope Monitor (panel stays visible; waveform can be paused manually)
        self.graph_widget = DecibelGraphWidget()
        self.graph_widget.ceilingDragged.connect(self._on_ceiling_dragged)
        self.graph_widget.floorDragged.connect(self._on_floor_dragged)
        root.addWidget(self.graph_widget, stretch=2)

        root.addWidget(_make_divider())

        # 3. Manual Audio Output Row (zero auto-connect, pure Volume Mixer + '?' guide)
        mode_row = QHBoxLayout()
        mode_row.setSpacing(6)
        lbl_m = QLabel("출력 설정")
        lbl_m.setObjectName("SectionTitle")
        lbl_m.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)
        mode_row.addWidget(lbl_m)

        mode_row.addSpacing(4)

        self.btn_open_mixer = QPushButton("")
        self.btn_open_mixer.setObjectName("IconBtn")
        self.btn_open_mixer.setFixedSize(28, 28)
        self.btn_open_mixer.setIcon(self._ico_sliders)
        self.btn_open_mixer.setIconSize(QSize(14, 14))
        self.btn_open_mixer.setToolTip("Windows 볼륨믹서 열기")
        self.btn_open_mixer.setCursor(Qt.PointingHandCursor)
        self.btn_open_mixer.clicked.connect(self._open_windows_app_mixer)
        mode_row.addWidget(self.btn_open_mixer)

        guide_tooltip = (
            "<b>수동 연결 안내</b><br>"
            "1. 볼륨믹서 아이콘을 눌러 Windows 볼륨믹서를 여세요.<br>"
            "2. 소리를 제한할 앱을 펼쳐 출력 장치를 "
            "<b>CABLE Input(VB-Audio Virtual Cable)</b>으로 지정하세요.<br>"
            "3. 입력 장치(마이크)는 기본값을 유지하고, 이 앱을 종료할 때는 "
            "출력 장치를 <b>기본값</b>으로 되돌려주세요.<br><br>"
            "<b>소리가 안 들릴 때 확인</b><br>"
            "우측 상단 헤드셋 목록에서 실제 스피커/헤드셋을 직접 선택해 보세요.<br>"
            "그래프가 바닥(-60 dB)에서 안 움직이면 Windows 설정 &gt; 개인 정보 &gt; 마이크에서 "
            "<b>데스크톱 앱의 마이크 액세스 허용</b>을 켜주세요."
        )
        self.btn_help = QPushButton("")
        self.btn_help.setObjectName("HelpBtn")
        self.btn_help.setFixedSize(26, 26)
        self.btn_help.setIcon(self._ico_help)
        self.btn_help.setIconSize(QSize(15, 15))
        self.btn_help.setToolTip(guide_tooltip)
        self.btn_help.setCursor(Qt.PointingHandCursor)
        self.btn_help.clicked.connect(self._show_help_tooltip)
        mode_row.addWidget(self.btn_help)

        mode_row.addSpacing(8)
        self.lbl_status_hint = ElidedLabel("보호 작동 중", min_width=120)
        self.lbl_status_hint.setObjectName("StatusText")
        self.lbl_status_hint.setStyleSheet(self._col_status_idle)
        self.lbl_status_hint.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        mode_row.addWidget(self.lbl_status_hint, stretch=1)

        root.addLayout(mode_row)
        root.addWidget(_make_divider())

        # 4. Fine Limiter Tuning Section (3 tracks, flat, zero card box)
        dyn_sec = QVBoxLayout()
        dyn_sec.setSpacing(6)

        lbl_dyn = QLabel("세부 리미터 튜닝")
        lbl_dyn.setObjectName("SectionTitle")
        lbl_dyn.setToolTip("리미터 반응 속도와 오디오 버퍼 안정성을 환경에 맞게 조절합니다.")
        lbl_dyn.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        dyn_sec.addWidget(lbl_dyn)

        _, self.slider_recovery, self.lbl_recovery = self._add_tune_row(
            dyn_sec,
            "복구 시간 (Recovery)",
            50,
            1000,
            "큰 소리 후 원래 음량으로 돌아오는 시간 (낮출수록 빠르게 복구, 너무 낮으면 음량 출렁임)",
            self._on_dyn_changed,
        )
        _, self.slider_ratio, self.lbl_ratio = self._add_tune_row(
            dyn_sec,
            "압축 비율 (Ratio)",
            2,
            50,
            "상한을 넘긴 소리를 누르는 강도 (낮출수록 자연스럽지만 상한 초과 소리가 일부 통과)",
            self._on_dyn_changed,
        )
        self._add_buffer_row(
            dyn_sec,
            "오디오 버퍼 (Buffer)",
            "소리 끊김을 막는 임시 저장 여유 (낮출수록 지연 감소, 너무 낮으면 소리 깨짐 증가)",
        )

        root.addLayout(dyn_sec)

    def eventFilter(self, watched, event) -> bool:  # noqa: N802
        if (
            event.type() == QEvent.Wheel
            and isinstance(watched, QSlider)
            and self._scroll_area.verticalScrollBar().isVisible()
            and not watched.hasFocus()
        ):
            event.ignore()
            return True
        return super().eventFilter(watched, event)

    def _add_tune_row(
        self,
        parent_layout: QVBoxLayout,
        label: str,
        vmin: int,
        vmax: int,
        meaning_tooltip: str,
        slot,
    ):
        row_widget = QWidget()
        row_widget.setObjectName("TuneRow")
        row_widget.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        row_widget.setToolTip(meaning_tooltip)

        row_lay = QHBoxLayout(row_widget)
        row_lay.setContentsMargins(4, 3, 4, 3)
        row_lay.setSpacing(14)

        lbl = QLabel(label)
        lbl.setMinimumWidth(156)
        lbl.setMinimumHeight(20)
        lbl.setSizePolicy(QSizePolicy.Minimum, QSizePolicy.Fixed)
        lbl.setToolTip(meaning_tooltip)
        lbl.setStyleSheet("color: #cfd5cb; font-weight: 500; background: transparent;")

        slider = QSlider(Qt.Horizontal)
        slider.setObjectName("FineSlider")
        slider.setRange(vmin, vmax)
        slider.setMinimumHeight(20)
        slider.setToolTip(meaning_tooltip)
        slider.valueChanged.connect(slot)
        slider.installEventFilter(self)

        val_lbl = QLabel("")
        val_lbl.setMinimumWidth(76)
        val_lbl.setMinimumHeight(20)
        val_lbl.setSizePolicy(QSizePolicy.Minimum, QSizePolicy.Fixed)
        val_lbl.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        val_lbl.setToolTip(meaning_tooltip)
        val_lbl.setStyleSheet(
            'color: #d8b272; font-family: Consolas, "Pretendard", monospace; font-weight: 600; background: transparent;'
        )

        row_lay.addWidget(lbl)
        row_lay.addWidget(slider, stretch=1)
        row_lay.addWidget(val_lbl)

        parent_layout.addWidget(row_widget)
        return row_widget, slider, val_lbl

    def _add_buffer_row(
        self,
        parent_layout: QVBoxLayout,
        label: str,
        meaning_tooltip: str,
    ) -> None:
        row_widget = QWidget()
        row_widget.setObjectName("TuneRow")
        row_widget.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        row_widget.setToolTip(meaning_tooltip)

        row_lay = QHBoxLayout(row_widget)
        row_lay.setContentsMargins(4, 3, 4, 3)
        row_lay.setSpacing(10)

        lbl = QLabel(label)
        lbl.setMinimumWidth(156)
        lbl.setMinimumHeight(20)
        lbl.setSizePolicy(QSizePolicy.Minimum, QSizePolicy.Fixed)
        lbl.setToolTip(meaning_tooltip)
        lbl.setStyleSheet("color: #cfd5cb; font-weight: 500; background: transparent;")

        self.btn_buf_scan = QPushButton("스캔")
        self.btn_buf_scan.setObjectName("SmallBtn")
        self.btn_buf_scan.setFixedHeight(24)
        self.btn_buf_scan.setMinimumWidth(48)
        self.btn_buf_scan.setCursor(Qt.PointingHandCursor)
        self.btn_buf_scan.setToolTip("2.5초간 현재 PC 오디오 지터를 측정해 권장 버퍼를 계산합니다.")
        self.btn_buf_scan.clicked.connect(self._on_start_buffer_scan)

        self.lbl_buf_rec = QLabel("권장 -- ms")
        self.lbl_buf_rec.setMinimumWidth(72)
        self.lbl_buf_rec.setMinimumHeight(20)
        self.lbl_buf_rec.setSizePolicy(QSizePolicy.Minimum, QSizePolicy.Fixed)
        self.lbl_buf_rec.setAlignment(Qt.AlignCenter)
        self.lbl_buf_rec.setToolTip(meaning_tooltip)
        self.lbl_buf_rec.setStyleSheet(
            'color: #7b8678; font-family: Consolas, "Pretendard", monospace; font-size: 11px; background: transparent;'
        )

        self.slider_buffer = QSlider(Qt.Horizontal)
        self.slider_buffer.setObjectName("FineSlider")
        self.slider_buffer.setRange(3, 20)  # 15 .. 100 ms in 5 ms steps
        self.slider_buffer.setMinimumHeight(20)
        self.slider_buffer.setToolTip(meaning_tooltip)
        self.slider_buffer.valueChanged.connect(self._on_buffer_slider_changed)
        self.slider_buffer.installEventFilter(self)

        self.btn_buf_apply = QPushButton("적용")
        self.btn_buf_apply.setObjectName("ApplyBtn")
        self.btn_buf_apply.setFixedHeight(24)
        self.btn_buf_apply.setMinimumWidth(48)
        self.btn_buf_apply.setEnabled(False)
        self.btn_buf_apply.setCursor(Qt.PointingHandCursor)
        self.btn_buf_apply.setToolTip("선택한 버퍼 수치를 오디오 스트림에 즉시 적용합니다.")
        self.btn_buf_apply.clicked.connect(self._on_apply_buffer)

        self.lbl_buffer = QLabel("")
        self.lbl_buffer.setMinimumWidth(76)
        self.lbl_buffer.setMinimumHeight(20)
        self.lbl_buffer.setSizePolicy(QSizePolicy.Minimum, QSizePolicy.Fixed)
        self.lbl_buffer.setAlignment(Qt.AlignRight | Qt.AlignVCenter)
        self.lbl_buffer.setToolTip(meaning_tooltip)
        self.lbl_buffer.setStyleSheet(
            'color: #d8b272; font-family: Consolas, "Pretendard", monospace; font-weight: 600; background: transparent;'
        )

        row_lay.addWidget(lbl)
        row_lay.addSpacing(4)
        row_lay.addWidget(self.btn_buf_scan)
        row_lay.addWidget(self.lbl_buf_rec)
        row_lay.addWidget(self.slider_buffer, stretch=1)
        row_lay.addWidget(self.btn_buf_apply)
        row_lay.addWidget(self.lbl_buffer)

        parent_layout.addWidget(row_widget)

    # ------------------------------------------------------------------
    # State <-> UI Sync
    # ------------------------------------------------------------------
    def _sync_ui_from_settings(self) -> None:
        self._updating_ui = True
        s = self._settings

        self.btn_power.setProperty("active", s.enabled)
        self.btn_power.setIcon(self._ico_power_on if s.enabled else self._ico_power_off)
        self.btn_power.setToolTip(
            "보호 켜짐 (클릭하여 바이패스)" if s.enabled else "바이패스 (클릭하여 보호 켜기)"
        )
        self.btn_power.style().unpolish(self.btn_power)
        self.btn_power.style().polish(self.btn_power)

        self.graph_widget.set_ceiling_db(s.ceiling_db)
        self.graph_widget.set_floor_db(s.floor_db)
        self.graph_widget.set_limiter_active(s.enabled)
        self.slider_recovery.setValue(int(round(s.recovery_ms)))
        self.slider_ratio.setValue(50 if s.ratio >= 50 else int(round(s.ratio)))
        self.slider_buffer.setValue(max(3, min(20, int(round(s.buffer_ms / 5.0)))))
        self._applied_buffer_ms = int(s.buffer_ms)
        self.btn_buf_apply.setEnabled(False)
        self._update_dyn_labels()

        self.btn_graph.setChecked(s.graph_enabled)
        self.btn_graph.setIcon(self._ico_wave_on if s.graph_enabled else self._ico_wave_off)
        self.btn_graph.setToolTip(
            "실시간 그래프 끄기 (게임 성능 최적화)" if s.graph_enabled else "실시간 그래프 켜기"
        )

        self.btn_pin.setChecked(s.always_on_top)
        self.btn_pin.setIcon(self._ico_pin_on if s.always_on_top else self._ico_pin_off)
        self.btn_pin.setToolTip("항상 위 고정 중 (클릭하여 해제)" if s.always_on_top else "항상 위 고정")
        self._updating_ui = False
        self._refresh_output_device_list()

    def _update_dyn_labels(self) -> None:
        s = self._settings
        self.lbl_recovery.setText(f"{s.recovery_ms:.0f} ms")
        self.lbl_ratio.setText("∞ : 1" if s.ratio >= 50 else f"{s.ratio:.0f} : 1")
        self.lbl_buffer.setText(f"{self.slider_buffer.value() * 5} ms")

    def _push_settings(self) -> None:
        self._settings.clamped()
        self._engine.update_settings(self._settings)
        self._save_timer.start()

    def _persist_settings(self) -> None:
        try:
            save_settings(self._settings)
        except Exception:
            pass

    def _set_status_style(self, is_lim: bool, is_boost: bool = False, is_notch: bool = False) -> None:
        state = "lim" if is_lim else ("notch" if is_notch else ("boost" if is_boost else "idle"))
        if state == self._status_state:
            return
        self._status_state = state
        # Leaf-widget local stylesheet swap (only on state transition at <=5Hz, zero full-window unpolish!)
        css = (
            self._col_status_lim
            if state == "lim"
            else (
                self._col_status_notch
                if state == "notch"
                else (self._col_status_boost if state == "boost" else self._col_status_idle)
            )
        )
        self.lbl_status_hint.setStyleSheet(css)

    def _apply_graph_mode(self, enabled: bool) -> None:
        self._engine.set_graph_active(enabled)
        self.graph_widget.set_graph_enabled(enabled)
        if enabled:
            if not self._ui_timer.isActive():
                self._ui_timer.start()
        else:
            self._ui_timer.stop()
            self._set_status_style(False, False)
            self._sync_static_status_once()

    def _refresh_output_device_list(self) -> None:
        prev_updating = self._updating_ui
        self._updating_ui = True
        try:
            devices = self._engine.list_output_devices()
            selected = self._settings.output_device
            auto_label = (
                f"자동 ({self._last_auto_device_name})"
                if self._last_auto_device_name and self._last_auto_device_name != "감지 중"
                else "자동 (기본 장치)"
            )
            self.combo_device.clear()
            self.combo_device.addItem(auto_label, "")
            sel_idx = 0
            for idx, name in enumerate(devices, start=1):
                self.combo_device.addItem(name, name)
                if selected and name.strip().lower() == selected.strip().lower():
                    sel_idx = idx
            if selected and sel_idx == 0:
                self.combo_device.addItem(selected, selected)
                sel_idx = self.combo_device.count() - 1
            self.combo_device.setCurrentIndex(sel_idx)
            self._update_device_combo_tooltip()
        finally:
            self._updating_ui = prev_updating

    def _update_device_display(self, active_name: str) -> None:
        if not active_name or active_name == self._last_auto_device_name:
            return
        self._last_auto_device_name = active_name
        if self.combo_device.count() > 0:
            auto_label = f"자동 ({active_name})" if active_name != "감지 중" else "자동 (기본 장치)"
            if self.combo_device.itemText(0) != auto_label:
                self.combo_device.setItemText(0, auto_label)
        self._update_device_combo_tooltip()

    def _update_device_combo_tooltip(self) -> None:
        cur = self.combo_device.currentText() or "감지 중"
        self.combo_device.setToolTip(
            f"현재 출력: {cur}\n소리가 안 들리면 목록에서 실제 헤드셋/스피커를 직접 선택하세요."
        )

    def _on_output_device_selected(self, index: int) -> None:
        if self._updating_ui or index < 0:
            return
        chosen = str(self.combo_device.itemData(index) or "").strip()
        if chosen == self._settings.output_device:
            return
        self._settings.output_device = chosen
        self._update_device_combo_tooltip()
        self._engine.apply_output_device(chosen)
        self._save_timer.start()
        QTimer.singleShot(550, self._sync_static_status_once)

    def _sync_static_status_once(self) -> None:
        t = self._engine.get_telemetry()
        if self.banner_vbcable.isVisible() != t.vbcable_missing:
            self.banner_vbcable.setVisible(t.vbcable_missing)
        self._update_device_display(t.device_name)
        self.graph_widget.set_limiter_active(t.limiter_active)

        if not self._settings.graph_enabled:
            self._set_status_style(False, False)
            if t.standby_reason:
                self.lbl_status_hint.setText(t.standby_reason)
            else:
                self.lbl_status_hint.setText("보호 작동 중 (그래프 꺼짐)")

    # ------------------------------------------------------------------
    # Control Handlers
    # ------------------------------------------------------------------
    def _on_toggle_power(self) -> None:
        self._settings.enabled = not self._settings.enabled
        self._sync_ui_from_settings()
        self._push_settings()
        if not self._settings.graph_enabled:
            self._set_status_style(False, False)
            self.lbl_status_hint.setText(
                "보호 작동 중 (그래프 꺼짐)" if self._settings.enabled else "리미터 꺼짐 (바이패스)"
            )

    def _on_graph_toggled(self, checked: bool) -> None:
        if self._updating_ui:
            return
        self._settings.graph_enabled = checked
        self.btn_graph.setIcon(self._ico_wave_on if checked else self._ico_wave_off)
        self.btn_graph.setToolTip(
            "실시간 그래프 끄기 (게임 성능 최적화)" if checked else "실시간 그래프 켜기"
        )
        self._apply_graph_mode(checked)
        self._push_settings()

    def _on_ceiling_dragged(self, db: float) -> None:
        self._settings.ceiling_db = db
        self._settings.clamped()
        self.graph_widget.set_ceiling_db(self._settings.ceiling_db)
        self.graph_widget.set_floor_db(self._settings.floor_db)
        self._push_settings()

    def _on_floor_dragged(self, db: float) -> None:
        self._settings.floor_db = db
        self._settings.clamped()
        self.graph_widget.set_floor_db(self._settings.floor_db)
        self._push_settings()

    def _on_retry_device_setup(self) -> None:
        self._engine.retry_device_setup()
        QTimer.singleShot(600, self._sync_static_status_once)

    @staticmethod
    def _open_windows_app_mixer() -> None:
        try:
            os.startfile("ms-settings:apps-volume")
        except Exception:
            pass

    def _show_help_tooltip(self) -> None:
        pos = self.btn_help.mapToGlobal(QPoint(0, self.btn_help.height() + 4))
        QToolTip.showText(pos, self.btn_help.toolTip(), self.btn_help)

    def _on_dyn_changed(self) -> None:
        if self._updating_ui:
            return
        self._settings.recovery_ms = float(self.slider_recovery.value())
        r_val = self.slider_ratio.value()
        self._settings.ratio = 100.0 if r_val >= 50 else float(r_val)
        self._update_dyn_labels()
        self._push_settings()

    def _on_buffer_slider_changed(self) -> None:
        if self._updating_ui:
            return
        sel_ms = self.slider_buffer.value() * 5
        self.lbl_buffer.setText(f"{sel_ms} ms")
        self.btn_buf_apply.setEnabled(sel_ms != self._applied_buffer_ms)

    def _on_start_buffer_scan(self) -> None:
        if self._scan_in_progress:
            return
        self._scan_in_progress = True
        self.btn_buf_scan.setEnabled(False)
        self.btn_buf_scan.setText("측정 중")
        self.lbl_buf_rec.setText("측정 중")
        self.lbl_buf_rec.setStyleSheet(
            'color: #d8b272; font-family: Consolas, "Pretendard", monospace; font-size: 11px; font-weight: 600; background: transparent;'
        )
        self._engine.start_buffer_scan()
        self._scan_timer.start()

    def _on_buffer_scan_finished(self) -> None:
        self._scan_in_progress = False
        rec_ms, jitter_ms = self._engine.finish_buffer_scan()
        self.btn_buf_scan.setEnabled(True)
        self.btn_buf_scan.setText("스캔")
        self.lbl_buf_rec.setText(f"권장 {rec_ms} ms")
        self.lbl_buf_rec.setToolTip(f"측정된 최대 오디오 지터: {jitter_ms:.1f} ms")
        self.lbl_buf_rec.setStyleSheet(
            'color: #5ab8c9; font-family: Consolas, "Pretendard", monospace; font-size: 11px; font-weight: 600; background: transparent;'
        )
        self.slider_buffer.setValue(max(3, min(20, int(round(rec_ms / 5.0)))))
        self.lbl_buffer.setText(f"{rec_ms} ms")
        self.btn_buf_apply.setEnabled(rec_ms != self._applied_buffer_ms)

    def _on_apply_buffer(self) -> None:
        sel_ms = self.slider_buffer.value() * 5
        self._settings.buffer_ms = sel_ms
        self._applied_buffer_ms = sel_ms
        self.lbl_buffer.setText(f"{sel_ms} ms")
        self.btn_buf_apply.setEnabled(False)
        self._engine.apply_buffer_ms(sel_ms)
        self._save_timer.start()

    def _on_pin_toggled(self, checked: bool) -> None:
        if self._updating_ui:
            return
        self._settings.always_on_top = checked
        self.btn_pin.setIcon(self._ico_pin_on if checked else self._ico_pin_off)
        self.btn_pin.setToolTip("항상 위 고정 중 (클릭하여 해제)" if checked else "항상 위 고정")
        self._apply_always_on_top(checked)
        self._push_settings()

    def _apply_always_on_top(self, on_top: bool) -> None:
        was_visible = self.isVisible()
        self.setWindowFlag(Qt.WindowStaysOnTopHint, bool(on_top))
        self.setWindowFlag(Qt.WindowCloseButtonHint, True)
        if was_visible:
            self.show()

    # ------------------------------------------------------------------
    # 20 FPS Telemetry Update (manual ON/OFF only; stays live while gaming)
    # ------------------------------------------------------------------
    def _on_telemetry_tick(self) -> None:
        if not self._settings.graph_enabled:
            return
        if self.isMinimized() or not self.isVisible():
            return

        t = self._engine.get_telemetry()

        if self.banner_vbcable.isVisible() != t.vbcable_missing:
            self.banner_vbcable.setVisible(t.vbcable_missing)

        self.graph_widget.push_sample(t.input_db, t.output_db, t.gain_reduction_db, t.limiter_active)

        # Update status label text at 5 Hz (every 4th frame) to eliminate per-frame layout work
        self._tick_counter = (self._tick_counter + 1) & 3
        if self._tick_counter == 0 or t.standby_reason:
            is_lim = bool(not t.standby_reason and t.is_limiting)
            is_notch = bool(not t.standby_reason and not is_lim and t.is_notching)
            is_boost = bool(not t.standby_reason and not is_lim and not is_notch and t.is_boosting)
            self._set_status_style(is_lim, is_boost, is_notch)

            if t.standby_reason:
                self.lbl_status_hint.setText(t.standby_reason)
            elif is_lim:
                self.lbl_status_hint.setText(f"차단 중 (-{t.gain_reduction_db:.1f} dB)")
            elif is_notch:
                self.lbl_status_hint.setText(f"이명 억제 중 ({t.tinnitus_freq_hz / 1000.0:.1f} kHz)")
            elif is_boost:
                self.lbl_status_hint.setText(f"증폭 중 (+{t.boost_db:.1f} dB)")
            else:
                self.lbl_status_hint.setText("보호 작동 중")

            self._update_device_display(t.device_name)

    # ------------------------------------------------------------------
    # Clean Shutdown
    # ------------------------------------------------------------------
    def closeEvent(self, event: QCloseEvent) -> None:
        self._cleanup()
        event.accept()

    def _cleanup(self) -> None:
        self._ui_timer.stop()
        self._scan_timer.stop()
        self._save_timer.stop()
        self._persist_settings()
        self._engine.stop()
