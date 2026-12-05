# ctxspan installer for Windows (fallback when Scoop is not available).
#
#   iwr https://raw.githubusercontent.com/e-sulimenko/ctxspan/main/scripts/install.ps1 -UseBasicParsing | iex
#   .\install.ps1 -Version v0.10.0
#
# Scoop is the primary Windows path: `scoop bucket add ctxspan ...` then
# `scoop install ctxspan`. This script exists for machines without Scoop.
#
# Exit codes: 0 ok · 1 usage · 2 unsupported platform · 3 download failed
#             4 checksum failed/missing · 5 install dir not writable · 6 smoke failed

[CmdletBinding()]
param(
    [string]$Version = "latest",
    [string]$Prefix = "$env:LOCALAPPDATA\ctxspan\bin",
    [switch]$DryRun
)

$ErrorActionPreference = "Stop"
$Asset = "ctxspan-windows-x86_64.exe"
$Releases = if ($env:CTXSPAN_RELEASES_URL) { $env:CTXSPAN_RELEASES_URL.TrimEnd("/") } else { "https://github.com/e-sulimenko/ctxspan/releases" }

function Fail([int]$Code, [string]$Message) {
    [Console]::Error.WriteLine("ctxspan install: $Message")
    exit $Code
}

if ($env:PROCESSOR_ARCHITECTURE -notin @("AMD64", "x86_64")) {
    Fail 2 "only x64 Windows is supported by this script; on arm64 use Scoop (scoop install ctxspan)"
}

if ($Version -eq "latest") {
    $Base = "$Releases/latest/download"
    $Tag = "latest"
} else {
    $Clean = $Version.TrimStart("v")
    if ($Clean -notmatch '^\d+\.\d+\.\d+([-.+][0-9A-Za-z.-]+)?$') {
        Fail 1 "not a version: $Version (expected 0.10.0 or v0.10.0)"
    }
    $Tag = "v$Clean"
    $Base = "$Releases/download/$Tag"
}

$Dest = Join-Path $Prefix "ctxspan.exe"

if ($DryRun) {
    Write-Output "version:     $Tag"
    Write-Output "asset:       $Asset"
    Write-Output "url:         $Base/$Asset"
    Write-Output "destination: $Dest"
    Write-Output "dry run: nothing was written"
    exit 0
}

$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("ctxspan-" + [System.Guid]::NewGuid().ToString("N") + ".exe")
$Sums = "$Tmp.SHA256SUMS"
try {
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$Base/$Asset" -OutFile $Tmp
    } catch {
        Fail 3 "cannot download $Base/$Asset (check the version and your connection)"
    }
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "$Base/SHA256SUMS" -OutFile $Sums
    } catch {
        Fail 4 "release has no SHA256SUMS at $Base/SHA256SUMS; refusing to install an unverified binary"
    }

    $entry = Get-Content -Path $Sums | Where-Object {
        $fields = $_ -split '\s+'
        $fields.Count -ge 2 -and $fields[1] -eq $Asset
    } | Select-Object -First 1
    if (-not $entry) {
        Fail 4 "no entry for $Asset in SHA256SUMS"
    }
    $expected = ($entry -split '\s+')[0].ToLower()
    if ($expected -notmatch '^[0-9a-f]{64}$') {
        Fail 4 "malformed checksum for $Asset in SHA256SUMS"
    }
    $actual = (Get-FileHash -Algorithm SHA256 -Path $Tmp).Hash.ToLower()
    if ($actual -ne $expected) {
        Fail 4 "checksum mismatch for $Asset (expected $expected, got $actual); nothing was installed"
    }

    $reported = (& $Tmp --version 2>$null | Select-Object -First 1)
    if (-not $reported -or -not $reported.StartsWith("ctxspan ")) {
        Fail 6 "the downloaded binary did not run; nothing was installed"
    }
    if ($Tag -ne "latest") {
        $expectedVersion = $Tag.TrimStart("v")
        $reportedVersion = ($reported -split '\s+')[1]
        if ($reportedVersion -ne $expectedVersion) {
            Write-Warning "release tag $Tag, binary reports $reportedVersion"
        }
    }

    if (-not (Test-Path -Path $Prefix)) {
        New-Item -ItemType Directory -Path $Prefix -Force | Out-Null
    }
    Move-Item -Force -Path $Tmp -Destination $Dest
    Write-Output "installed $reported -> $Dest"

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ';') -notcontains $Prefix) {
        Write-Output "PATH: add $Prefix to your user PATH, then open a new terminal"
    }
    Write-Output "next: ctxspan setup"
    exit 0
} finally {
    Remove-Item -Force -ErrorAction SilentlyContinue $Tmp, $Sums
}
