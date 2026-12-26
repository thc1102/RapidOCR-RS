#!/usr/bin/env pwsh
# Download, verify and extract the official ONNX Runtime 1.31.0 Windows x64
# runtime, then print the directory containing onnxruntime.dll/onnxruntime.lib.
#
# Environment:
#   ORT_CACHE_DIR  Cache root (default: <repo>/.cache)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$Version = '1.31.0'
$Archive = "onnxruntime-win-x64-$Version.zip"
$Url = "https://github.com/microsoft/onnxruntime/releases/download/v$Version/$Archive"
$Sha256 = '3958d8a44984160692c1b4ffd0de3cb48f8c39f9d34bb31e433db06e30b82195'
$CacheDir = if ($env:ORT_CACHE_DIR) { $env:ORT_CACHE_DIR } else { Join-Path $Root '.cache' }
$Tarball = Join-Path $CacheDir $Archive
$Dest = Join-Path $CacheDir "onnxruntime-win-x64-$Version"
$LibDir = Join-Path $Dest 'lib'
$Required = @(
    'lib/onnxruntime.dll',
    'lib/onnxruntime.lib',
    'lib/onnxruntime_providers_shared.dll',
    'lib/onnxruntime_providers_shared.lib'
)

function Write-Log {
    param([string]$Message)
    [Console]::Error.WriteLine($Message)
}

function Test-Checksum {
    param([string]$Path, [string]$Expected)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $false }
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
    return $actual -eq $Expected
}

New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

if (-not (Test-Checksum -Path $Tarball -Expected $Sha256)) {
    $partial = "$Tarball.part.$PID"
    Write-Log "fetching $Url"
    try {
        $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
        if (-not $curl) { $curl = Get-Command curl -ErrorAction SilentlyContinue }
        if ($curl) {
            & $curl.Source '-fL' '--retry' '3' '--retry-delay' '2' '--connect-timeout' '20' '--max-time' '300' '-o' $partial $Url
            if ($LASTEXITCODE -ne 0) { throw "download failed: $Url" }
        } else {
            Invoke-WebRequest -Uri $Url -OutFile $partial
        }
        if (-not (Test-Checksum -Path $partial -Expected $Sha256)) {
            throw "checksum mismatch for $Archive"
        }
        Move-Item -Force -LiteralPath $partial -Destination $Tarball
    } finally {
        if (Test-Path -LiteralPath $partial -PathType Leaf) {
            Remove-Item -Force -LiteralPath $partial
        }
    }
} else {
    Write-Log "ok       $Archive (cached)"
}

$missing = $false
foreach ($rel in $Required) {
    if (-not (Test-Path -LiteralPath (Join-Path $Dest $rel) -PathType Leaf)) {
        $missing = $true
    }
}
if ($missing) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($Tarball)
    try {
        foreach ($entry in $zip.Entries) {
            foreach ($rel in $Required) {
                if ($entry.FullName -eq "onnxruntime-win-x64-$Version/$rel") {
                    $target = Join-Path $Dest $rel
                    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
                    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $target, $true)
                }
            }
        }
    } finally {
        $zip.Dispose()
    }
    foreach ($rel in $Required) {
        $path = Join-Path $Dest $rel
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            throw "archive $Archive is missing $rel"
        }
    }
}

Write-Output $LibDir
