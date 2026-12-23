@echo off
setlocal

rem Starts Claude Code in the folder you run this from.
rem Optional: pass a folder to start there instead, e.g.  claude-here C:\Projects\myapp

if not "%~1"=="" (
    cd /d "%~1" || (
        echo Folder not found: %~1
        pause
        exit /b 1
    )
)

rem Use the default install location if claude isn't on PATH yet
where claude >nul 2>nul || set "PATH=%USERPROFILE%\.local\bin;%PATH%"

where claude >nul 2>nul || (
    echo Claude Code was not found. Install it first from PowerShell:
    echo     irm https://claude.ai/install.ps1 ^| iex
    pause
    exit /b 1
)

echo Starting Claude Code in %CD%
claude
if errorlevel 1 pause
