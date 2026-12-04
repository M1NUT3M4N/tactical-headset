@echo off
cd /d "%~dp0"
if exist ".venv\Scripts\pythonw.exe" (
    start "" ".venv\Scripts\pythonw.exe" "tactical_headset.py"
) else (
    start "" pythonw "tactical_headset.py"
)
