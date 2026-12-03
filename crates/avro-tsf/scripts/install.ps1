# Installs or removes the Avro Bengali text service.
#
#   install.ps1              build both DLLs, install them and register the IME
#   install.ps1 -SkipBuild   register DLLs that are already installed
#   install.ps1 -Uninstall   remove the registration and the installed DLLs
#
# Windows only offers a text service that is registered machine-wide, so this
# script has to run elevated once. It copies the 64-bit DLL to System32 and the
# 32-bit DLL to SysWOW64, registers both with regsvr32, and adds the profile to
# the Bengali (Bangladesh) keyboard list of the current user.
#
# Called without administrator rights it re-launches itself through UAC and
# returns, so the prompt is the whole interactive cost. When a prompt is not
# possible (an unattended session, or policy that hides it), open PowerShell
# as administrator and run the same file from there.
param(
    [switch]$Uninstall,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'

$TipId = '0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}'

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

# $PSScriptRoot is the script's own directory under both pwsh and
# powershell.exe; $MyInvocation.MyCommand.Path is empty on pwsh 7 and would
# make the whole script fail on its first line. The fallback covers dot-sourcing.
function Get-ScriptPath {
    if ($PSScriptRoot) {
        return (Join-Path $PSScriptRoot 'install.ps1')
    }
    return $MyInvocation.MyCommand.Path
}

function Get-RepoRoot {
    $script = Get-ScriptPath
    $here = Split-Path -Parent $script
    return (Resolve-Path (Join-Path $here '..\..\..')).Path
}

function Add-LanguageProfile {
    # Rebuild the list instead of appending to whatever an earlier IME left
    # behind. English is the Windows fallback layout, and Bengali contains
    # exactly one input method: Avro Phonetic. This prevents duplicate
    # "Bangla (Bangladesh) - US keyboard" entries in Win+Space.
    $list = New-WinUserLanguageList 'en-US'
    $english = $list[0]
    $englishTips = $english.PSObject.Properties['InputMethodTips'].Value
    $englishTips.Clear()
    $englishTips.Add('0409:00000409') | Out-Null

    $bengali = (New-WinUserLanguageList 'bn-BD')[0]
    $bengaliTips = $bengali.PSObject.Properties['InputMethodTips'].Value
    $bengaliTips.Clear()
    $bengaliTips.Add($TipId) | Out-Null
    $list.Add($bengali)

    Set-WinUserLanguageList $list -Force
}

function Remove-LanguageProfile {
    $list = Get-WinUserLanguageList
    $bengali = $list | Where-Object { $_.LanguageTag -eq 'bn-BD' }
    if ($bengali -and ($bengali.InputMethodTips -contains $TipId)) {
        $bengali.InputMethodTips.Remove($TipId) | Out-Null
        Set-WinUserLanguageList $list -Force
    }
}

$repo = Get-RepoRoot
$x64 = Join-Path $repo 'target\release\avro_tsf.dll'
$x86 = Join-Path $repo 'target\i686-pc-windows-msvc\release\avro_tsf.dll'
$system64 = Join-Path $env:SystemRoot 'System32'
$system32 = Join-Path $env:SystemRoot 'SysWOW64'

if (-not (Test-Administrator)) {
    $arguments = if ($Uninstall) { '-Uninstall' } else { '' }
    if ($SkipBuild) { $arguments = ($arguments + ' -SkipBuild').Trim() }
    $command = "& '$(Get-ScriptPath)' $arguments"
    Write-Host 'Asking Windows for administrator rights...'
    # -NoExit keeps the elevated window open, so its last lines stay readable
    # after the work is done.
    Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList @(
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-NoExit',
        '-Command',
        $command
    )
    return
}

if ($Uninstall) {
    Remove-LanguageProfile
    foreach ($pair in @(@($system64, 'regsvr32.exe'), @($system32, 'regsvr32.exe'))) {
        $folder = $pair[0]
        $dll = Join-Path $folder 'avro_tsf.dll'
        if (Test-Path $dll) {
            Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\regsvr32.exe') -ArgumentList @('/s', '/u', $dll) -Wait
        }
    }
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $system64 'avro_tsf.dll'), (Join-Path $system32 'avro_tsf.dll')
    Write-Host 'Avro Bengali removed.'
    return
}

if (-not $SkipBuild) {
    Push-Location $repo
    try {
        cargo build --release -p avro-tsf
        if ($LASTEXITCODE -ne 0) { throw 'the x64 build failed' }
        cargo build --release -p avro-tsf --target i686-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { throw 'the x86 build failed' }
    } finally {
        Pop-Location
    }
}

foreach ($pair in @($x64, $x86)) {
    if (-not (Test-Path $pair)) {
        throw "$pair is missing; run without -SkipBuild"
    }
}

Copy-Item -Force $x64 (Join-Path $system64 'avro_tsf.dll')
Copy-Item -Force $x86 (Join-Path $system32 'avro_tsf.dll')
Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\regsvr32.exe') -ArgumentList @('/s', (Join-Path $system64 'avro_tsf.dll')) -Wait
Start-Process -FilePath (Join-Path $env:SystemRoot 'SysWOW64\regsvr32.exe') -ArgumentList @('/s', (Join-Path $system32 'avro_tsf.dll')) -Wait

Add-LanguageProfile

Write-Host 'Avro Bengali is installed.'
Write-Host 'Press Win+Space, or click the input indicator, and pick Bengali (Bangladesh) - Avro Bengali.'
Write-Host 'The selected Windows profile controls whether typing is Bengali or English.'



