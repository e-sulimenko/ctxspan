# Host: Windows. This file runs on Windows only — it builds the Windows file with
# the MSVC toolchain. The other hosts have their own file with the host in the name:
#   scripts/build-binaries-macos.sh     — macOS host (Apple, Linux and Windows files)
#   scripts/build-binaries-ubuntu.sh    — Ubuntu / Linux host (Linux and Windows files)
#
# Release binaries of ctxspan for Windows 10/11 x64.
#
#   .\scripts\build-binaries-windows.ps1
#   .\scripts\build-binaries-windows.ps1 windows-x86_64
#
# Needs: rustup with the MSVC toolchain (`rustup default stable-msvc`) and the
# Visual Studio C++ build tools. Files land in dist\ (gitignored). The release
# workflow builds the same file on windows-latest.

[CmdletBinding()]
param(
    [Parameter(Position = 0, ValueFromRemainingArguments = $true)]
    [string[]] $Only = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$HostScript = 'scripts/build-binaries-windows.ps1'
$HostLabel = 'Windows'

function Stop-With([string] $Message) {
    [Console]::Error.WriteLine("FAIL: $Message")
    exit 1
}

# name, short name, triple. This host builds the MSVC file only.
$Targets = @(
    @{ Name = 'ctxspan-windows-x86_64.exe'; Short = 'windows-x86_64'; Triple = 'x86_64-pc-windows-msvc' }
)

if ($env:OS -ne 'Windows_NT') {
    Stop-With "$HostScript runs on $HostLabel only; see scripts/ for the other hosts"
}

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root
$Dist = Join-Path $Root 'dist'

$Allowed = @($Targets | ForEach-Object { $_.Short })

foreach ($arg in $Only) {
    if ($Allowed -notcontains $arg) {
        Stop-With "$HostScript does not build '$arg'; on $HostLabel it builds: $($Allowed -join ' ')"
    }
}

foreach ($tool in @('cargo', 'rustup')) {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        Stop-With "$tool is not installed"
    }
}

$selected = @($Targets | Where-Object { $Only.Count -eq 0 -or $Only -contains $_.Short })

$metadata = cargo metadata --format-version 1 --no-deps --color never | Out-String
if ($LASTEXITCODE -ne 0) {
    Stop-With 'cargo metadata failed'
}
# Respects CARGO_TARGET_DIR and .cargo/config, so the copy step looks where cargo wrote.
$TargetRoot = ($metadata | ConvertFrom-Json).target_directory

New-Item -ItemType Directory -Force -Path $Dist | Out-Null

foreach ($target in $selected) {
    Write-Host "== $($target.Name)  ($($target.Triple))"
    rustup target add $target.Triple
    if ($LASTEXITCODE -ne 0) {
        Stop-With "rustup target add $($target.Triple) failed"
    }
    cargo build --locked --release -p ctxspan --target $target.Triple
    if ($LASTEXITCODE -ne 0) {
        Stop-With "cargo build failed for $($target.Triple)"
    }
    $source = Join-Path $TargetRoot (Join-Path $target.Triple 'release\ctxspan.exe')
    if (-not (Test-Path $source)) {
        Stop-With "binary not found for $($target.Triple) under $TargetRoot"
    }
    $dest = Join-Path $Dist $target.Name
    Copy-Item -Path $source -Destination $dest -Force
    Write-Host "    $dest"
}

$notes = Join-Path $Dist 'README.txt'
$lines = @(
    'ctxspan release binaries. One file per machine, not per point release.'
    ''
    "Built by $HostScript on $HostLabel (MSVC)."
    ''
    'ctxspan-windows-x86_64.exe'
    '  Windows 10 and 11, 64-bit. No separate installer.'
    ''
    'Each host builds its own files: scripts/build-binaries-macos.sh on macOS,'
    'scripts/build-binaries-ubuntu.sh on Ubuntu/Linux, and this script on Windows.'
    'The GitHub workflow on a v* tag publishes all five names plus SHA256SUMS.'
)
Set-Content -Path $notes -Value $lines -Encoding ASCII

Write-Host ''
Write-Host "done. files are in $Dist"
Write-Host "which system each file runs on: $notes"
