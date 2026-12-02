@echo off
rem 32:9 test build, 5120x1440, DLSS Performance. Play-MyRig.cmd is the normal game.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\play-wide.ps1" %*
echo.
pause
