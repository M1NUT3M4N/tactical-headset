"""Entry point for Tactical Headset v0.15."""

from __future__ import annotations

import ctypes
import os
import signal
import sys
from pathlib import Path

# Prevent NumPy/OpenBLAS from spawning 16+ idle worker threads & huge virtual memory reservations
os.environ.setdefault("OPENBLAS_NUM_THREADS", "1")
os.environ.setdefault("OMP_NUM_THREADS", "1")
os.environ.setdefault("MKL_NUM_THREADS", "1")
os.environ.setdefault("NUMEXPR_NUM_THREADS", "1")

from PySide6.QtGui import QFont  # noqa: E402
from PySide6.QtWidgets import QApplication, QMessageBox  # noqa: E402

ROOT_DIR = Path(__file__).resolve().parent
if str(ROOT_DIR) not in sys.path:
    sys.path.insert(0, str(ROOT_DIR))

from ui.main_window import MainWindow, load_bundled_fonts, load_headset_icon  # noqa: E402

ERROR_ALREADY_EXISTS = 183


def _acquire_single_instance_mutex() -> int | None:
    kernel32 = ctypes.windll.kernel32
    handle = kernel32.CreateMutexW(None, False, "Global\\Tactical_Headset_Limiter_Mutex_v1")
    if not handle:
        return None
    if kernel32.GetLastError() == ERROR_ALREADY_EXISTS:
        kernel32.CloseHandle(handle)
        return 0
    return handle


def main() -> int:
    try:
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Utility.TacticalHeadset.015")
    except Exception:
        pass

    app = QApplication(sys.argv)
    app.setApplicationName("Tactical Headset v0.15")
    load_bundled_fonts()
    app.setFont(QFont("Pretendard", 9))
    app.setWindowIcon(load_headset_icon())

    mutex = _acquire_single_instance_mutex()
    if mutex == 0:
        QMessageBox.information(
            None,
            "Tactical Headset v0.15",
            "이미 실행 중입니다.",
        )
        return 0

    window = MainWindow()
    window.show()

    signal.signal(signal.SIGINT, lambda *_: window.close())

    try:
        return app.exec()
    finally:
        if mutex:
            try:
                ctypes.windll.kernel32.CloseHandle(mutex)
            except Exception:
                pass


if __name__ == "__main__":
    raise SystemExit(main())
