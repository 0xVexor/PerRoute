@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%SCRIPT_DIR%install-perroute-helper.ps1"
if errorlevel 1 (
  echo.
  echo Setup hit an error. Press any key to close...
  pause >nul
)
