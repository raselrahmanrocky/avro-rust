# Builds the release artefacts into a clean staging folder:
#
#   Avro Keyboard.exe   the only primary executable (Top Bar, tray, hook host,
#                       Settings dialog, Layout Viewer and TSF helper)
#   avro_tsf.dll        the single 64-bit text service installed by
#                       `Avro Keyboard.exe --install-tsf`
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -SkipBuild
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -IncludeX86
#
# -IncludeX86 adds x86\avro_tsf.dll for 32-bit host processes. Without it the
# package ships only the single x64 DLL, which is what the default packaging
# instruction asks for.
param(
    [switch]$SkipBuild,
    [switch]$IncludeX86,
    [string]$Output = ''
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Output)) {
    $Output = Join-Path $root 'dist'
}
if ([string]::IsNullOrWhiteSpace($Output) -or $Output.Trim() -eq [System.IO.Path]::GetPathRoot($Output)) {
    throw 'Refusing to use a filesystem root as the package output directory.'
}

$exe = Join-Path $root 'target\release\avro-keyboard.exe'
$x64Dll = Join-Path $root 'target\release\avro_tsf.dll'
$x86Dll = Join-Path $root 'target\i686-pc-windows-msvc\release\avro_tsf.dll'

if (-not $SkipBuild) {
    Push-Location $root
    try {
        cargo build --release -p avro-ui --features topbar,settings --bin avro-keyboard
        if ($LASTEXITCODE -ne 0) { throw 'the release Avro Keyboard build failed' }
        cargo build --release -p avro-tsf
        if ($LASTEXITCODE -ne 0) { throw 'the release x64 TSF build failed' }
        if ($IncludeX86) {
            cargo build --release -p avro-tsf --target i686-pc-windows-msvc
            if ($LASTEXITCODE -ne 0) { throw 'the release x86 TSF build failed' }
        }
    } finally {
        Pop-Location
    }
}

foreach ($required in @($exe, $x64Dll)) {
    if (-not (Test-Path -LiteralPath $required)) {
        throw "$required is missing; build without -SkipBuild"
    }
}
if ($IncludeX86 -and -not (Test-Path -LiteralPath $x86Dll)) {
    throw "$x86Dll is missing; install the i686-pc-windows-msvc target or build without -IncludeX86"
}

# Assemble in a staging folder first so a failed copy never leaves a half
# package, then replace the requested output folder.
$stage = Join-Path $root 'target\package\Avro Keyboard'
if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -ItemType Directory -Path $stage -Force | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'Avro Keyboard.exe') -Force
Copy-Item -LiteralPath $x64Dll -Destination (Join-Path $stage 'avro_tsf.dll') -Force
if ($IncludeX86) {
    $x86Folder = Join-Path $stage 'x86'
    New-Item -ItemType Directory -Path $x86Folder -Force | Out-Null
    Copy-Item -LiteralPath $x86Dll -Destination (Join-Path $x86Folder 'avro_tsf.dll') -Force
}

if (Test-Path -LiteralPath $Output) {
    Remove-Item -LiteralPath $Output -Recurse -Force
}
$parent = Split-Path -Parent ([System.IO.Path]::GetFullPath($Output))
if ($parent -and -not (Test-Path -LiteralPath $parent)) {
    New-Item -ItemType Directory -Path $parent -Force | Out-Null
}
Copy-Item -LiteralPath $stage -Destination $Output -Recurse

Write-Host "Package written to $Output"
Get-ChildItem -LiteralPath $Output -Recurse -File | ForEach-Object {
    $relative = $_.FullName.Substring((Resolve-Path -LiteralPath $Output).Path.Length + 1)
    $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host ("  {0,-24} {1,10} bytes  sha256 {2}" -f $relative, $_.Length, $hash)
}
