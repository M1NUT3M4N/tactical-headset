@echo off
cd /d "%~dp0"
echo Building Peltor_ComTac_VI_v0.5.exe ...
".venv\Scripts\pyinstaller.exe" --clean --noconfirm Peltor_ComTac_VI_v0.5.spec
if %ERRORLEVEL% EQU 0 (
    echo.
    echo Build complete: dist\Peltor_ComTac_VI_v0.5.exe
) else (
    echo Build failed!
)
pause
