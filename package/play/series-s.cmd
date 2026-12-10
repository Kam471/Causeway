@echo off
rem Starts the game as an Xbox Series S, without the launcher.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -SeriesS %*
echo.
pause
