@echo off
rem double click to build, any arguments are passed on to build.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build.ps1" %*
pause
