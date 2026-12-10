@echo off
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
echo Building Tactical_Headset_v0.18.exe (Zero-GPU Pure Rust Native) ...
cargo build --release
if %ERRORLEVEL% EQU 0 (
    if not exist "dist" mkdir "dist"
    copy /Y "target\release\tactical_headset.exe" "dist\Tactical_Headset_v0.18.exe" >nul
    echo.
    echo Build complete: dist\Tactical_Headset_v0.18.exe
) else (
    echo Build failed!
)
pause
