#!/usr/bin/env pwsh
# Run cargo test on Windows with the official ONNX Runtime DLLs placed next to
# every test executable. Windows may ship an older onnxruntime.dll system-wide
# (for example 1.17.1 from Windows ML); the application directory wins the
# loader's search order.
#
# Usage:
#   pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/test.ps1 [-Release]

param(
    [switch]$Release
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$fetchScript = Join-Path $PSScriptRoot 'fetch_ort.ps1'
$ortLib = (& $fetchScript | Out-String).Trim()
if (-not $ortLib) {
    throw "fetch_ort.ps1 did not print the ONNX Runtime lib directory"
}
$env:ORT_LIB_PATH = $ortLib
$env:ORT_PREFER_DYNAMIC_LINK = '1'

$profileArgs = @()
if ($Release) {
    $profileArgs = @('--release')
}

$jsonLines = & cargo test @profileArgs --locked --no-run --message-format=json
if ($LASTEXITCODE -ne 0) {
    throw "cargo test --no-run failed with exit code $LASTEXITCODE"
}
$exeDirs = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
foreach ($line in @($jsonLines)) {
    if (-not $line -or -not $line.StartsWith('{')) {
        continue
    }
    try {
        $message = $line | ConvertFrom-Json
    } catch {
        continue
    }
    if ($message.reason -eq 'compiler-artifact' -and $message.executable) {
        $dir = Split-Path -Parent $message.executable
        if ($dir) {
            [void]$exeDirs.Add($dir)
        }
    }
}
if ($exeDirs.Count -eq 0) {
    throw "cargo test --no-run reported no executable artifacts"
}
$dlls = @('onnxruntime.dll', 'onnxruntime_providers_shared.dll')
$dllHashes = @{}
foreach ($dll in $dlls) {
    $source = Join-Path $ortLib $dll
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "missing ONNX Runtime DLL: $source"
    }
    $dllHashes[$dll] = (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash
}
foreach ($dir in $exeDirs) {
    foreach ($dll in $dlls) {
        $source = Join-Path $ortLib $dll
        $destination = Join-Path $dir $dll
        if (Test-Path -LiteralPath $destination -PathType Leaf) {
            $destinationHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $destination).Hash
            if ($destinationHash -eq $dllHashes[$dll]) {
                continue
            }
            Remove-Item -Force -LiteralPath $destination
        }
        Copy-Item -LiteralPath $source -Destination $destination -Force
    }
}

& cargo test @profileArgs --locked
if ($LASTEXITCODE -ne 0) {
    throw "cargo test failed with exit code $LASTEXITCODE"
}
