@echo off
rem As Play-Wide.cmd, with the build in experimental\ and every fix that is not measured yet turned on. May be unstable.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\play-wide.ps1" -Experimental -Preload auto %*
echo.
pause
