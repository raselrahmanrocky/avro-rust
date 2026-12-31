# Installs or removes the Avro Bengali text service.
#
#   install.ps1              build both DLLs, install them and register the IME
#   install.ps1 -SkipBuild   register DLLs that are already installed
#   install.ps1 -Uninstall   remove the registration and the installed DLLs
#
# Windows only offers a text service that is registered machine-wide, so this
# script has to run elevated once. It copies the 64-bit DLL to System32 and the
# 32-bit DLL to SysWOW64, registers both with regsvr32, and adds the single
# Avro Keyboard - Bangla profile to the Bengali (Bangladesh) keyboard list of
# the current user. Obsolete fixed and ANSI profiles and tips are removed.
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
$LegacyTipIds = @(
    '0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}',
    '0409:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}'
)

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

# PowerShell 7 loads the International module but cannot marshal its
# language-list calls ("Cannot marshal parameter #2"), so the install has to
# run under Windows PowerShell. install.cmd selects it; this keeps a direct
# `pwsh -File install.ps1` working as well.
if ($PSVersionTable.PSEdition -eq 'Core') {
    $windowsPowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $forward = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Get-ScriptPath))
    if ($Uninstall) { $forward += '-Uninstall' }
    if ($SkipBuild) { $forward += '-SkipBuild' }
    & $windowsPowerShell @forward
    exit $LASTEXITCODE
}

function Get-RepoRoot {
    $script = Get-ScriptPath
    $here = Split-Path -Parent $script
    return (Resolve-Path (Join-Path $here '..\..\..')).Path
}

function Add-RegisteredBengaliProfiles {
    param([System.Collections.ArrayList] $BengaliTips)

    # Keep every enabled Bengali TSF profile in the language list. This is
    # deliberately registry-driven rather than tied to one other IME: Avro and
    # any other installed Bengali text service must remain manually
    # selectable, while the TSF default-profile API chooses Avro as default.
    $hives = @(
        'HKLM:\SOFTWARE\Microsoft\CTF\TIP',
        'HKCU:\SOFTWARE\Microsoft\CTF\TIP'
    )
    foreach ($hive in $hives) {
        if (-not (Test-Path $hive)) { continue }
        foreach ($tip in Get-ChildItem $hive -ErrorAction SilentlyContinue) {
            $languageProfiles = Join-Path $tip.PSPath 'LanguageProfile\0x00000845'
            if (-not (Test-Path $languageProfiles)) { continue }
            foreach ($profile in Get-ChildItem $languageProfiles -ErrorAction SilentlyContinue) {
                if ($profile.PSChildName -notmatch '^\{[0-9A-Fa-f-]{36}\}$') { continue }
                $values = Get-ItemProperty $profile.PSPath -ErrorAction SilentlyContinue
                if ($values.Enable -eq 0) { continue }
                $id = "0845:$($tip.PSChildName)$($profile.PSChildName)"
                if (-not ($BengaliTips -contains $id)) {
                    $BengaliTips.Add($id) | Out-Null
                }
            }
        }
    }
}

function Add-LanguageProfile {
    # Preserve the user's existing English and Bengali input methods. Other
    # registered IMEs, including BornoTSF, stay enabled and manually
    # selectable; Avro is added to the Bengali list without replacing them.
    $list = Get-WinUserLanguageList
    $english = $list | Where-Object { $_.LanguageTag -eq 'en-US' } | Select-Object -First 1
    if (-not $english) {
        $english = (New-WinUserLanguageList 'en-US')[0]
        $list.Insert(0, $english)
    }

    $bengali = $list | Where-Object { $_.LanguageTag -eq 'bn-BD' } | Select-Object -First 1
    if (-not $bengali) {
        $bengali = (New-WinUserLanguageList 'bn-BD')[0]
        $list.Add($bengali)
    }
    foreach ($language in $list) {
        $tips = $language.PSObject.Properties['InputMethodTips'].Value
        if (-not $tips) { continue }
        foreach ($id in $LegacyTipIds) {
            if ($tips -contains $id) { $tips.Remove($id) | Out-Null }
        }
    }
    $bengaliTips = $bengali.PSObject.Properties['InputMethodTips'].Value
    if (-not ($bengaliTips -contains $TipId)) {
        $bengaliTips.Add($TipId) | Out-Null
    }
    Add-RegisteredBengaliProfiles -BengaliTips $bengaliTips

    Set-WinUserLanguageList $list -Force
}

function Remove-LanguageProfile {
    $list = Get-WinUserLanguageList
    $ids = @($TipId) + $LegacyTipIds
    $changed = $false
    foreach ($language in $list) {
        $tips = $language.PSObject.Properties['InputMethodTips'].Value
        foreach ($id in $ids) {
            if ($tips -contains $id) {
                $tips.Remove($id) | Out-Null
                $changed = $true
            }
        }
    }
    if ($changed) { Set-WinUserLanguageList $list -Force }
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
    Write-Host ('If no prompt appears, open Terminal as administrator and run:')
    Write-Host ('  powershell.exe -NoProfile -ExecutionPolicy Bypass -File "{0}"' -f (Get-ScriptPath))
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
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $system64 'avro_tsf.dll'), (Join-Path $system32 'avro_tsf.dll'), (Join-Path $system64 'avro_tsf.ico'), (Join-Path $system32 'avro_tsf.ico')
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

# A text service is loaded into every host that has taken focus, so the DLL
# in the system directory is usually open while its replacement is copied.
# Windows lets a loaded image be renamed even though it cannot be overwritten,
# so the old file is moved aside and the new one takes its name; running
# applications keep the old image until they restart, and every host started
# afterwards loads this build.
function Install-Dll {
    param([string]$Source, [string]$Destination)

    try {
        Copy-Item -Force $Source $Destination -ErrorAction Stop
        return
    } catch {
        $folder = Split-Path -Parent $Destination
        $name = [System.IO.Path]::GetFileNameWithoutExtension($Destination)
        $backup = Join-Path $folder "$name.previous.$(Get-Date -Format yyyyMMddHHmmss).dll"
        Move-Item -Force $Destination $backup -ErrorAction Stop
        Copy-Item -Force $Source $Destination -ErrorAction Stop
        Write-Host "The previous DLL was in use and is kept as $backup."
    }
}

Install-Dll -Source $x64 -Destination (Join-Path $system64 'avro_tsf.dll')
Install-Dll -Source $x86 -Destination (Join-Path $system32 'avro_tsf.dll')
# Older installations used an external icon file. The profile now uses the
# Windows built-in Bengali indicator, so remove those stale files.
Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $system64 'avro_tsf.ico'), (Join-Path $system32 'avro_tsf.ico')
foreach ($pair in @(
    @((Join-Path $env:SystemRoot 'System32\regsvr32.exe'), (Join-Path $system64 'avro_tsf.dll')),
    @((Join-Path $env:SystemRoot 'SysWOW64\regsvr32.exe'), (Join-Path $system32 'avro_tsf.dll'))
)) {
    $process = Start-Process -FilePath $pair[0] -ArgumentList @('/s', $pair[1]) -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        throw "registration failed for $($pair[1]) with exit code $($process.ExitCode)"
    }
}

Add-LanguageProfile

Write-Host 'Avro Bengali is installed.'
Write-Host 'Press Win+Space, or click the input indicator, and pick Bengali (Bangladesh) - Avro Keyboard - Bangla.'
Write-Host 'English and ANSI output automatically switch to the native US keyboard.'
Write-Host 'Restart any application that was already open so it loads this build; a running app keeps the previous DLL.'



