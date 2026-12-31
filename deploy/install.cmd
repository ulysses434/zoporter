@echo off
rem zoporter installer wrapper for Windows.
rem Runs install.ps1 with ExecutionPolicy Bypass so no policy changes are needed.
rem Usage: install.cmd [path-to-zoporter.exe] [role]
setlocal
set "DIR=%~dp0"
set "PS=%DIR%install.ps1"
if not exist "%PS%" (
  echo [zoporter] install.ps1 not found next to install.cmd
  exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%PS%" %*
exit /b %ERRORLEVEL%
