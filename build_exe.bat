@echo off
cd /d "%~dp0"
echo Building Tactical_Headset_v0.16.exe ...
".venv\Scripts\pyinstaller.exe" --clean --noconfirm Tactical_Headset_v0.16.spec
if %ERRORLEVEL% EQU 0 (
    echo.
    echo Build complete: dist\Tactical_Headset_v0.16.exe
) else (
    echo Build failed!
)
pause
