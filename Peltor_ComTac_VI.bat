@echo off
cd /d "%~dp0"
if exist ".venv\Scripts\pythonw.exe" (
    start "" ".venv\Scripts\pythonw.exe" "peltor_comtac_vi.py"
) else (
    start "" pythonw "peltor_comtac_vi.py"
)
