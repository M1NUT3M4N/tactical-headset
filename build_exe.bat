@echo off
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
echo Building Tactical_Headset_v0.17.exe (Pure Rust Native) ...
cargo build --release
if %ERRORLEVEL% EQU 0 (
    if not exist "dist" mkdir "dist"
    copy /Y "target\release\tactical_headset.exe" "dist\Tactical_Headset_v0.17.exe" >nul
    echo.
    echo Build complete: dist\Tactical_Headset_v0.17.exe
) else (
    echo Build failed!
)
pause
