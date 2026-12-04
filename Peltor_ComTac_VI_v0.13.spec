# -*- mode: python ; coding: utf-8 -*-
"""Lean PyInstaller onefile spec for Peltor ComTac VI v0.13 (Low-Spec Optimized + Built-in Tinnitus Guard)."""

from PyInstaller.utils.hooks import collect_data_files, collect_dynamic_libs

sd_datas = collect_data_files('_sounddevice_data')
sd_bins = collect_dynamic_libs('_sounddevice_data')

a = Analysis(
    ['peltor_comtac_vi.py'],
    pathex=[],
    binaries=sd_bins,
    datas=[
        ('assets/peltor_comtac_vi.png', 'assets'),
        ('assets/peltor_comtac_vi.ico', 'assets'),
        ('assets/chevron_down.svg', 'assets'),
        ('assets/fonts/Pretendard-Regular.ttf', 'assets/fonts'),
        ('assets/fonts/Pretendard-Medium.ttf', 'assets/fonts'),
        ('assets/fonts/Pretendard-SemiBold.ttf', 'assets/fonts'),
        ('assets/fonts/Pretendard-Bold.ttf', 'assets/fonts'),
    ] + sd_datas,
    hiddenimports=[
        'comtypes',
        'comtypes.stream',
        'pycaw',
        'pycaw.pycaw',
        'sounddevice',
        '_sounddevice_data',
        'cffi',
        '_cffi_backend',
        'numpy',
        'PySide6.QtSvg',
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'tkinter',
        'unittest',
        'pydoc',
        'xmlrpc',
        'PySide6.QtWebEngineCore',
        'PySide6.QtWebEngineWidgets',
        'PySide6.QtWebEngineQuick',
        'PySide6.QtWebChannel',
        'PySide6.QtWebSockets',
        'PySide6.QtPdf',
        'PySide6.QtPdfWidgets',
        'PySide6.QtQuick',
        'PySide6.QtQuickWidgets',
        'PySide6.QtQuick3D',
        'PySide6.QtQml',
        'PySide6.Qt3DCore',
        'PySide6.Qt3DRender',
        'PySide6.Qt3DInput',
        'PySide6.Qt3DLogic',
        'PySide6.Qt3DExtras',
        'PySide6.QtMultimedia',
        'PySide6.QtMultimediaWidgets',
        'PySide6.QtSql',
        'PySide6.QtNetwork',
        'PySide6.QtOpenGL',
        'PySide6.QtOpenGLWidgets',
        'PySide6.QtDesigner',
        'PySide6.QtHelp',
        'PySide6.QtCharts',
        'PySide6.QtGraphs',
        'PySide6.QtDataVisualization',
        'PySide6.QtBluetooth',
        'PySide6.QtNfc',
        'PySide6.QtPositioning',
        'PySide6.QtLocation',
        'PySide6.QtRemoteObjects',
        'PySide6.QtSensors',
        'PySide6.QtSerialPort',
        'PySide6.QtTextToSpeech',
        'PySide6.QtXml',
        'PySide6.QtPrintSupport',
        'PySide6.QtTest',
        'PySide6.QtStateMachine',
        'PySide6.QtSpatialAudio',
        'PySide6.QtHttpServer',
        'PySide6.QtGraphsWidgets',
    ],
    noarchive=False,
    optimize=1,
)

DROP_BIN_PREFIXES = (
    'qt6webengine',
    'qt6quick',
    'qt6qml',
    'qt6pdf',
    'qt6multimedia',
    'qt63d',
    'qt6network',
    'qt6opengl',
    'qt6sql',
    'qt6designer',
    'qt6charts',
    'qt6graphs',
    'qt6bluetooth',
    'qt6positioning',
    'qt6location',
    'qt6remoteobjects',
    'qt6sensors',
    'qt6serialport',
    'qt6texttospeech',
    'qt6xml',
    'qt6printsupport',
    'qt6virtualkeyboard',
    'qt6shadertools',
    'opengl32sw.dll',
    'd3dcompiler_47.dll',
)


def _keep_entry(entry):
    name = entry[0].lower().replace('\\', '/')
    base = name.rsplit('/', 1)[-1]
    if any(base.startswith(p) for p in DROP_BIN_PREFIXES):
        return False
    if '/translations/' in name and not base.endswith('_ko.qm'):
        return False
    return True


a.binaries = [b for b in a.binaries if _keep_entry(b)]
a.datas = [d for d in a.datas if _keep_entry(d)]

pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name='Peltor_ComTac_VI_v0.13',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=False,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon='assets/peltor_comtac_vi.ico',
)
