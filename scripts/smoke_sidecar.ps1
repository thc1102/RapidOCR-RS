#!/usr/bin/env pwsh
# Start a real Windows named-pipe sidecar, send one request through the bundled
# client, and verify the recognized fixture text. Requires the small models.
#
# Usage:
#   pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/smoke_sidecar.ps1 [-Bin <exe>]

param(
    [string]$Bin = '',
    [string]$PipeName = '',
    [string]$ModelsDir = '',
    [string]$Image = ''
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)

$Root = Split-Path -Parent $PSScriptRoot
if (-not $Bin) {
    $Bin = Join-Path (Join-Path $Root 'target') 'release\rapidocr-rs.exe'
}
if (-not (Test-Path -LiteralPath $Bin -PathType Leaf)) {
    throw "missing binary: $Bin (build with scripts/build.ps1)"
}
$Bin = (Resolve-Path -LiteralPath $Bin).Path
if (-not $ModelsDir) {
    $ModelsDir = Join-Path $Root 'models'
}
if (-not (Test-Path -LiteralPath (Join-Path $ModelsDir 'PP-OCRv6_det_small.onnx') -PathType Leaf)) {
    throw "missing models: run scripts/fetch_models.ps1 small first"
}
$ModelsDir = (Resolve-Path -LiteralPath $ModelsDir).Path.TrimEnd('\')
if (-not $Image) {
    $Image = Join-Path (Join-Path $Root 'tests') 'fixtures\sample_en_zh.png'
}
if (-not (Test-Path -LiteralPath $Image -PathType Leaf)) {
    throw "missing fixture image: $Image"
}
$Image = (Resolve-Path -LiteralPath $Image).Path
if (-not $PipeName) {
    $PipeName = "rapidocr-rs-smoke-$PID-$(Get-Random)"
}

$LogDir = Join-Path $Root 'target'
New-Item -ItemType Directory -Force -Path $LogDir | Out-Null
$OutLog = Join-Path $LogDir "smoke-sidecar-$PID.out.log"
$ErrLog = Join-Path $LogDir "smoke-sidecar-$PID.err.log"

$process = $null
try {
    $arguments = @(
        'serve',
        '--pipe-name', ('"' + $PipeName + '"'),
        '--models-dir', ('"' + $ModelsDir + '"'),
        '--tier', 'small'
    )
    $process = Start-Process -FilePath $Bin -ArgumentList $arguments -PassThru -NoNewWindow `
        -RedirectStandardOutput $OutLog -RedirectStandardError $ErrLog

    $ready = $false
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        if ($process.HasExited) {
            break
        }
        $pipe = $null
        try {
            $pipe = New-Object System.IO.Pipes.NamedPipeClientStream('.', $PipeName, [System.IO.Pipes.PipeDirection]::InOut)
            $pipe.Connect(200)
            $ready = $true
        } catch {
            $ready = $false
        } finally {
            if ($pipe) {
                $pipe.Dispose()
            }
        }
        if ($ready) {
            break
        }
        Start-Sleep -Milliseconds 100
    }
    if (-not $ready) {
        $errText = ''
        if (Test-Path -LiteralPath $ErrLog -PathType Leaf) {
            $errText = Get-Content -Raw -LiteralPath $ErrLog
        }
        throw "sidecar did not create named pipe $PipeName in time`n$errText"
    }

    $output = & $Bin client --pipe-name $PipeName --json $Image
    $exitCode = $LASTEXITCODE
    if ($exitCode -ne 0) {
        throw "client exited with code $exitCode`n$($output -join "`n")"
    }
    $text = $output -join "`n"
    if ($text -notmatch 'RapidOCR-RS 2026') {
        throw "unexpected OCR output`n$text"
    }
    if ($text -notmatch '文档图片识别测试') {
        throw "missing Chinese line in OCR output`n$text"
    }
    Write-Output 'sidecar smoke test passed'
} finally {
    if ($process) {
        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
            try {
                $process.WaitForExit()
            } catch {
            }
        }
    }
    foreach ($log in @($OutLog, $ErrLog)) {
        if (Test-Path -LiteralPath $log -PathType Leaf) {
            Remove-Item -Force -LiteralPath $log -ErrorAction SilentlyContinue
        }
    }
}
