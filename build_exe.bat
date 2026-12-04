@echo off
cd /d "%~dp0"
echo Building Peltor_ComTac_VI_v0.13.exe ...
".venv\Scripts\pyinstaller.exe" --clean --noconfirm Peltor_ComTac_VI_v0.13.spec
if %ERRORLEVEL% EQU 0 (
    echo.
    echo Build complete: dist\Peltor_ComTac_VI_v0.13.exe
) else (
    echo Build failed!
)
pause
