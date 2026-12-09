"""Flat architectural pro-audio QSS theme for Tactical Headset v0.16.

Design rules:
- Pretendard typography throughout
- Unified 2px corner radius across every interactive control, graph frame, and ceiling tag
- Icon-only SVG action buttons (zero redundant labels)
- Zero nested cards, zero pills, zero accent borders, zero status dots, zero emojis
"""

APP_STYLESHEET = """
QMainWindow, QWidget {
    background-color: #111412;
    color: #e2e5de;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
}

QToolTip {
    background-color: #181d19;
    color: #ede6d6;
    border: 1px solid #384239;
    border-radius: 2px;
    padding: 7px 11px;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
}

QFrame#Divider {
    background-color: #232a24;
    border: none;
    max-height: 1px;
    min-height: 1px;
}

QFrame#MissingDriverBanner {
    background-color: #1f1a13;
    border: 1px solid #4a3d28;
    border-radius: 2px;
}

QWidget#TuneRow {
    background-color: transparent;
    border-radius: 2px;
}

QWidget#TuneRow:hover {
    background-color: #181d19;
}

QLabel#TitleLabel {
    font-family: "Pretendard", sans-serif;
    font-size: 16px;
    font-weight: 700;
    color: #f0ece1;
    letter-spacing: 0.3px;
    background: transparent;
}

QLabel#VersionLabel {
    font-family: "Pretendard", sans-serif;
    font-size: 11px;
    font-weight: 600;
    color: #8f998c;
    background: transparent;
}

QLabel#SubtitleLabel {
    font-family: "Pretendard", sans-serif;
    font-size: 11px;
    font-weight: 400;
    color: #869083;
    background: transparent;
}

QLabel#SectionTitle {
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    font-weight: 600;
    color: #c8a46b;
    background: transparent;
}

QLabel#DeviceText {
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    font-weight: 500;
    color: #b7c1b3;
    background: transparent;
}

QLabel#StatusText {
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    font-weight: 600;
    background: transparent;
}

QPushButton {
    background-color: #1a201b;
    color: #dde1d9;
    border: 1px solid #2e372f;
    border-radius: 2px;
    padding: 4px 10px;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    font-weight: 500;
}

QPushButton:hover {
    background-color: #222923;
    border-color: #465347;
}

QPushButton:pressed {
    background-color: #151a16;
}

QPushButton#IconBtn {
    background-color: #1a201b;
    border: 1px solid #2e372f;
    border-radius: 2px;
    padding: 0px;
}

QPushButton#IconBtn:hover {
    background-color: #232b24;
    border-color: #4c5a4d;
}

QPushButton#IconBtn:pressed {
    background-color: #141915;
}

QPushButton#IconBtn:checked {
    background-color: #29241a;
    border-color: #b5925b;
}

QPushButton#HelpBtn {
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 2px;
    padding: 0px;
}

QPushButton#HelpBtn:hover {
    background-color: #1c221d;
    border-color: #364037;
}

QPushButton#PowerBtn[active="true"] {
    background-color: #1e3822;
    border: 1px solid #488542;
    border-radius: 2px;
    padding: 0px;
}

QPushButton#PowerBtn[active="true"]:hover {
    background-color: #26472b;
    border-color: #5ca655;
}

QPushButton#PowerBtn[active="false"] {
    background-color: #311c19;
    border: 1px solid #9e473a;
    border-radius: 2px;
    padding: 0px;
}

QPushButton#PowerBtn[active="false"]:hover {
    background-color: #3e231f;
    border-color: #bd5748;
}

QPushButton#BannerActionBtn {
    background-color: #302618;
    border: 1px solid #9e7f4e;
    color: #f4e6c8;
    padding: 4px 11px;
    font-size: 12px;
    font-weight: 600;
    border-radius: 2px;
}

QPushButton#BannerActionBtn:hover {
    background-color: #3d311f;
}

QPushButton#SmallBtn {
    background-color: #1a201b;
    color: #cfd5cb;
    border: 1px solid #2e372f;
    border-radius: 2px;
    padding: 2px 9px;
    font-size: 11px;
    font-weight: 500;
}

QPushButton#SmallBtn:hover {
    background-color: #232b24;
    border-color: #4c5a4d;
}

QPushButton#SmallBtn:disabled {
    color: #626b60;
    background-color: #151916;
    border-color: #242b25;
}

QPushButton#ApplyBtn {
    background-color: #2d2417;
    color: #f0dfb8;
    border: 1px solid #b5925b;
    border-radius: 2px;
    padding: 2px 9px;
    font-size: 11px;
    font-weight: 600;
}

QPushButton#ApplyBtn:hover {
    background-color: #3b2f1e;
    border-color: #d8b272;
}

QPushButton#ApplyBtn:disabled {
    background-color: #151916;
    color: #5b6359;
    border-color: #242b25;
}

QSlider::groove:horizontal {
    height: 4px;
    background: #232a24;
    border-radius: 2px;
}

QSlider#FineSlider::sub-page:horizontal {
    background: #b5925b;
    border-radius: 2px;
}

QSlider#FineSlider::handle:horizontal {
    background: #eae4d6;
    border: 1px solid #b5925b;
    width: 10px;
    height: 14px;
    margin: -6px 0;
    border-radius: 2px;
}

QComboBox {
    background-color: #171c18;
    border: 1px solid #2e372f;
    border-radius: 2px;
    padding: 2px 26px 2px 9px;
    color: #e2e5de;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    min-height: 22px;
}

QComboBox QLineEdit {
    background: transparent;
    border: none;
    padding: 0px;
    margin: 0px;
    color: #e2e5de;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
}

QComboBox:hover {
    border-color: #5b695c;
}

QComboBox::drop-down {
    subcontrol-origin: padding;
    subcontrol-position: top right;
    border: none;
    width: 24px;
}

QComboBox::down-arrow {
    image: url("__CHEVRON_DOWN_SVG__");
    width: 10px;
    height: 10px;
}

QComboBox#DeviceCombo {
    background-color: #161b17;
    border: 1px solid #2b342c;
    border-radius: 2px;
    padding: 2px 24px 2px 8px;
    color: #cfd5cb;
    font-family: "Pretendard", sans-serif;
    font-size: 12px;
    font-weight: 500;
    min-height: 22px;
}

QComboBox#DeviceCombo:hover {
    background-color: #1c221d;
    border-color: #4c5a4d;
    color: #e6eae2;
}

QComboBox#DeviceCombo::drop-down {
    subcontrol-origin: padding;
    subcontrol-position: top right;
    border: none;
    width: 22px;
}

QComboBox#DeviceCombo::down-arrow {
    image: url("__CHEVRON_DOWN_SVG__");
    width: 10px;
    height: 10px;
}

QComboBox QAbstractItemView {
    background-color: #161b17;
    color: #e2e5de;
    selection-background-color: #2a251c;
    selection-color: #f2e5c9;
    border: 1px solid #353f36;
}

QScrollArea#MainScroll {
    background-color: #111412;
    border: none;
}

QScrollBar:vertical {
    background: #111412;
    width: 6px;
    margin: 2px 0;
}

QScrollBar::handle:vertical {
    background: #2d362e;
    min-height: 28px;
    border-radius: 2px;
}

QScrollBar::handle:vertical:hover {
    background: #b5925b;
}

QScrollBar::add-line:vertical,
QScrollBar::sub-line:vertical,
QScrollBar::add-page:vertical,
QScrollBar::sub-page:vertical {
    height: 0;
    background: none;
}
"""
