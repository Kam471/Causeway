@echo off
rem As Play-Wide.cmd, with DLSS Quality instead of Performance: sharper glass and reflections for about 2 fps.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\play-wide.ps1" -Dlss quality %*
echo.
pause
