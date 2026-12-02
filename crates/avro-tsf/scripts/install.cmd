@echo off
rem Double-click this file to install Avro Bengali.
rem It asks Windows for administrator rights, runs install.ps1 and keeps the
rem window open so the result can be read.
setlocal
cd /d "%~dp0"

where pwsh >nul 2>&1
if errorlevel 1 (
    set "PS=powershell.exe"
) else (
    set "PS=pwsh.exe"
)

%PS% -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
echo.
echo If a permission window appeared, finish the install there.
echo When it says 'Avro Bengali is installed', press Win+Space and pick it.
pause
