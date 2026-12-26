#!/usr/bin/env pwsh
# Fetch the PP-OCRv6 ONNX models used by rapidocr-rs and verify their SHA-256.
#
# Usage:
#   pwsh -NoProfile -File scripts/fetch_models.ps1 [tiny|small|medium|all ...]
#
# Environment:
#   MODELS_DIR   Destination directory (default: <repo>/models)

param(
    [Parameter(Position = 0, ValueFromRemainingArguments = $true)]
    [string[]]$Tiers
)

$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$Dest = if ($env:MODELS_DIR) { $env:MODELS_DIR } else { Join-Path $Root 'models' }
$Base = 'https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0'

function Write-Log {
    param([string]$Message)
    [Console]::Error.WriteLine($Message)
}

function Get-Model {
    param([string]$RelativePath, [string]$Name, [string]$Expected)
    $Target = Join-Path $Dest $Name
    if (Test-Path -LiteralPath $Target -PathType Leaf) {
        $existing = (Get-FileHash -Algorithm SHA256 -LiteralPath $Target).Hash.ToLowerInvariant()
        if ($existing -eq $Expected) {
            Write-Log "ok       $Name (cached)"
            return
        }
        Write-Log "refetch  $Name (checksum mismatch)"
    }
    $partial = "$Target.part.$PID"
    $url = "$Base/$RelativePath"
    Write-Log "fetch    $Name"
    try {
        $curl = Get-Command curl.exe -ErrorAction SilentlyContinue
        if (-not $curl) { $curl = Get-Command curl -ErrorAction SilentlyContinue }
        if ($curl) {
            & $curl.Source '-fL' '--retry' '3' '--retry-delay' '2' '--connect-timeout' '15' '--max-time' '600' '-o' $partial $url
            if ($LASTEXITCODE -ne 0) { throw "download failed: $url" }
        } else {
            Invoke-WebRequest -Uri $url -OutFile $partial
        }
        $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $partial).Hash.ToLowerInvariant()
        if ($actual -ne $Expected) {
            throw "checksum mismatch for $Name : expected $Expected, got $actual"
        }
        Move-Item -Force -LiteralPath $partial -Destination $Target
        Write-Log "verified $Name"
    } finally {
        if (Test-Path -LiteralPath $partial -PathType Leaf) {
            Remove-Item -Force -LiteralPath $partial
        }
    }
}

if (-not $Tiers -or $Tiers.Count -eq 0) {
    $Tiers = @('small')
}
$tierList = New-Object System.Collections.Generic.List[string]
foreach ($arg in $Tiers) {
    switch ($arg) {
        'tiny' { $tierList.Add('tiny') }
        'small' { $tierList.Add('small') }
        'medium' { $tierList.Add('medium') }
        'all' {
            $tierList.Add('tiny')
            $tierList.Add('small')
            $tierList.Add('medium')
        }
        default {
            Write-Log "unknown tier: $arg (expected tiny, small, medium, or all)"
            exit 2
        }
    }
}

New-Item -ItemType Directory -Force -Path $Dest | Out-Null

$tinyDictDone = $false
$normalDictDone = $false
foreach ($tier in $tierList) {
    switch ($tier) {
        'tiny' {
            Get-Model 'onnx/PP-OCRv6/det/PP-OCRv6_det_tiny.onnx' 'PP-OCRv6_det_tiny.onnx' 'f42c0fbd294d95eac1a550e131b277dac97462c8025fa4b6c3cec1b7894bd3d5'
            Get-Model 'onnx/PP-OCRv6/rec/PP-OCRv6_rec_tiny.onnx' 'PP-OCRv6_rec_tiny.onnx' 'e16e242de5937ad92609223f19bc2aff3727ee40b095f996907c24749bad251b'
            if (-not $tinyDictDone) {
                Get-Model 'paddle/PP-OCRv6/rec/PP-OCRv6_rec_tiny/ppocrv6_tiny_dict.txt' 'ppocrv6_tiny_dict.txt' 'c5cbe34ef40c29c4df07ed012bf96569cb69a2d2a01a07027e9f13cb832bd9cd'
                $tinyDictDone = $true
            }
        }
        'small' {
            Get-Model 'onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx' 'PP-OCRv6_det_small.onnx' '090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f'
            Get-Model 'onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx' 'PP-OCRv6_rec_small.onnx' '6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884'
            if (-not $normalDictDone) {
                Get-Model 'paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt' 'ppocrv6_dict.txt' 'b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d'
                $normalDictDone = $true
            }
        }
        'medium' {
            Get-Model 'onnx/PP-OCRv6/det/PP-OCRv6_det_medium.onnx' 'PP-OCRv6_det_medium.onnx' '92078b7355007ccfffcd4c8cd441a3afd4538904d06881b29a155e1e679907c2'
            Get-Model 'onnx/PP-OCRv6/rec/PP-OCRv6_rec_medium.onnx' 'PP-OCRv6_rec_medium.onnx' 'eef444829dbbe18d7fea59a3f6eb75647518d2b3a9568d27c92e42940204894b'
            if (-not $normalDictDone) {
                Get-Model 'paddle/PP-OCRv6/rec/PP-OCRv6_rec_small/ppocrv6_dict.txt' 'ppocrv6_dict.txt' 'b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d'
                $normalDictDone = $true
            }
        }
    }
}

Get-Model 'onnx/PP-OCRv4/cls/ch_ppocr_mobile_v2.0_cls_mobile.onnx' 'ch_ppocr_mobile_v2.0_cls_infer.onnx' 'e47acedf663230f8863ff1ab0e64dd2d82b838fceb5957146dab185a89d6215c'
Write-Log "models ready in $Dest"
