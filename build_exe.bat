@echo off
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
echo Building Tactical_Headset_v0.2.6.exe (Zero-GPU Lock-Free Pure Rust) ...
cargo build --release
if %ERRORLEVEL% EQU 0 (
    if not exist "dist" mkdir "dist"
    copy /Y "target\release\tactical_headset.exe" "dist\Tactical_Headset_v0.2.6.exe" >nul
    echo.
    echo Build complete: dist\Tactical_Headset_v0.2.6.exe
) else (
    echo Build failed!
)
pause
