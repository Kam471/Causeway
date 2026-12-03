@echo off
rem As Play-Wide.cmd, with the build and switches of the last clean long drive.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\play-wide.ps1" -Safe %*
echo.
pause
