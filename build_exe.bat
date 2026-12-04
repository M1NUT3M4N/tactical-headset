@echo off
cd /d "%~dp0"
echo Building Tactical_Headset_v0.14.exe ...
".venv\Scripts\pyinstaller.exe" --clean --noconfirm Tactical_Headset_v0.14.spec
if %ERRORLEVEL% EQU 0 (
    echo.
    echo Build complete: dist\Tactical_Headset_v0.14.exe
) else (
    echo Build failed!
)
pause
