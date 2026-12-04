@echo off
rem As Play-Wide.cmd, with DLSS Balanced instead of Performance: sharper glass and reflections for about 1 fps.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\play-wide.ps1" -Dlss balanced %*
echo.
pause
