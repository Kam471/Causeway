@echo off
rem Names the game folder (the one with game_scarlett_master.exe) for launch.ps1.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\configure.ps1" %*
pause
