@echo off
rem Double-click this file to install Avro Bengali.
rem It asks Windows for administrator rights, runs install.ps1 and keeps the
rem window open so the result can be read.
setlocal
cd /d "%~dp0"

rem Windows PowerShell, not PowerShell 7: the Get-/Set-WinUserLanguageList
rem cmdlets fail there with "Cannot marshal parameter #2".
set "PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"

"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
echo.
echo If a permission window appeared, finish the install there.
echo When it says 'Avro Bengali is installed', press Win+Space and pick it.
pause
