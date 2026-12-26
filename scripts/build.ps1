#!/usr/bin/env pwsh
# Build rapidocr-rs against the official ONNX Runtime 1.31.0 Windows x64 library.
#
# Usage:
#   pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/build.ps1 [-DebugBuild]

param(
    [switch]$DebugBuild,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$CargoArgs
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$profileArgs = @('--release')
if ($DebugBuild) {
    $profileArgs = @()
}
$extraArgs = @()
if ($CargoArgs) {
    $extraArgs = $CargoArgs
}

$fetchScript = Join-Path $PSScriptRoot 'fetch_ort.ps1'
$ortLib = (& $fetchScript | Out-String).Trim()
if (-not $ortLib) {
    throw "fetch_ort.ps1 did not print the ONNX Runtime lib directory"
}
$env:ORT_LIB_PATH = $ortLib
$env:ORT_PREFER_DYNAMIC_LINK = '1'

& cargo build @profileArgs --locked @extraArgs
if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE"
}
