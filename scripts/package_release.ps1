#!/usr/bin/env pwsh
# Package the already-built Windows release binary with ONNX Runtime and the
# app-local Microsoft Visual C++ runtime DLLs for a zero-install zip bundle.
#
# Usage:
#   pwsh -NoProfile -ExecutionPolicy Bypass -File scripts/package_release.ps1
#
# Environment:
#   ORT_LIB_DIR  Directory containing the ONNX Runtime DLLs
#   CRT_DIR      Directory containing Microsoft.VC*.CRT's DLLs

param(
    [string]$OrtLibDir = $env:ORT_LIB_DIR,
    [string]$CrtDir = $env:CRT_DIR
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

function Write-Log {
    param([string]$Message)
    [Console]::Error.WriteLine($Message)
}

function Find-CrtDir {
    $bases = New-Object System.Collections.Generic.List[string]
    if ($env:VCToolsRedistDir) {
        $bases.Add($env:VCToolsRedistDir)
    }
    $programFilesX86 = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFilesX86)
    $programFiles = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)
    if ($programFilesX86) {
        $vswhere = Join-Path $programFilesX86 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
            $installations = & $vswhere '-latest' '-products' '*' '-requires' 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' '-property' 'installationPath'
            foreach ($installPath in $installations) {
                if ($installPath) {
                    $bases.Add((Join-Path $installPath 'VC\Redist\MSVC'))
                }
            }
        }
    }
    $vsRoots = @()
    if ($programFilesX86) {
        $vsRoots += (Join-Path $programFilesX86 'Microsoft Visual Studio')
    }
    if ($programFiles) {
        $vsRoots += (Join-Path $programFiles 'Microsoft Visual Studio')
    }
    foreach ($vsRoot in $vsRoots) {
        if (Test-Path -LiteralPath $vsRoot -PathType Container) {
            foreach ($edition in @(Get-ChildItem -LiteralPath $vsRoot -Directory -ErrorAction SilentlyContinue)) {
                foreach ($year in @(Get-ChildItem -LiteralPath $edition.FullName -Directory -ErrorAction SilentlyContinue)) {
                    $redist = Join-Path $year.FullName 'VC\Redist\MSVC'
                    if (Test-Path -LiteralPath $redist -PathType Container) {
                        $bases.Add($redist)
                    }
                }
            }
        }
    }
    foreach ($base in $bases) {
        if (-not (Test-Path -LiteralPath $base -PathType Container)) { continue }
        $x64Candidates = New-Object System.Collections.Generic.List[string]
        $directX64 = Join-Path $base 'x64'
        if (Test-Path -LiteralPath $directX64 -PathType Container) {
            $x64Candidates.Add($directX64)
        }
        $versionDirs = @(Get-ChildItem -LiteralPath $base -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending)
        foreach ($versionDir in $versionDirs) {
            $candidate = Join-Path $versionDir.FullName 'x64'
            if (Test-Path -LiteralPath $candidate -PathType Container) {
                $x64Candidates.Add($candidate)
            }
        }
        foreach ($x64 in $x64Candidates) {
            $crtDirs = @(Get-ChildItem -LiteralPath $x64 -Directory -ErrorAction SilentlyContinue |
                Where-Object { $_.Name -like 'Microsoft.VC*.CRT' } |
                Sort-Object Name -Descending)
            foreach ($crt in $crtDirs) {
                if (Test-Path -LiteralPath (Join-Path $crt.FullName 'vcruntime140.dll') -PathType Leaf) {
                    return $crt.FullName
                }
            }
        }
    }
    throw "cannot locate the Visual C++ x64 redistributable CRT DLLs; set CRT_DIR to the Microsoft.VC143.CRT directory"
}

$CargoToml = Get-Content -Raw -LiteralPath (Join-Path $Root 'Cargo.toml')
$versionMatch = [regex]::Match($CargoToml, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "cannot read version from Cargo.toml"
}
$Version = $versionMatch.Groups[1].Value
$OrtVersion = '1.31.0'
$Bin = Join-Path $Root 'target\release\rapidocr-rs.exe'
if (-not (Test-Path -LiteralPath $Bin -PathType Leaf)) {
    throw "missing binary: $Bin (run scripts/build.ps1 first)"
}
if (-not $OrtLibDir) {
    $OrtLibDir = Join-Path $Root ".cache\onnxruntime-win-x64-$OrtVersion\lib"
}
if (-not (Test-Path -LiteralPath $OrtLibDir -PathType Container)) {
    throw "missing ONNX Runtime lib directory: $OrtLibDir"
}
if (-not $CrtDir) {
    $CrtDir = Find-CrtDir
}
if (-not (Test-Path -LiteralPath $CrtDir -PathType Container)) {
    throw "missing CRT directory: $CrtDir"
}

$Arch = 'x86_64'
$Name = "rapidocr-rs-$Version-$Arch-windows"
$Dist = Join-Path $Root 'dist'
$Out = Join-Path $Dist $Name
$ZipPath = Join-Path $Dist "$Name.zip"
$ShaPath = "$ZipPath.sha256"

if (Test-Path -LiteralPath $Out) {
    Remove-Item -Recurse -Force -LiteralPath $Out
}
foreach ($path in @($ZipPath, $ShaPath)) {
    if (Test-Path -LiteralPath $path) {
        Remove-Item -Force -LiteralPath $path
    }
}
New-Item -ItemType Directory -Force -Path (Join-Path $Out 'docs'), (Join-Path $Out 'models') | Out-Null

Copy-Item -LiteralPath $Bin -Destination (Join-Path $Out 'rapidocr-rs.exe')
foreach ($dll in @('onnxruntime.dll', 'onnxruntime_providers_shared.dll')) {
    $source = Join-Path $OrtLibDir $dll
    if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
        throw "missing ONNX Runtime library: $source"
    }
    Copy-Item -LiteralPath $source -Destination (Join-Path $Out $dll)
}
$crtDlls = @(Get-ChildItem -LiteralPath $CrtDir -Filter '*.dll' -File)
if ($crtDlls.Count -eq 0) {
    throw "no DLLs found in CRT directory: $CrtDir"
}
foreach ($crtDll in $crtDlls) {
    Copy-Item -LiteralPath $crtDll.FullName -Destination (Join-Path $Out $crtDll.Name)
}

Copy-Item -LiteralPath (Join-Path $Root 'LICENSE') -Destination $Out
Copy-Item -LiteralPath (Join-Path $Root 'README.md') -Destination $Out
Copy-Item -LiteralPath (Join-Path $Root 'THIRD_PARTY_NOTICES.md') -Destination $Out
Copy-Item -LiteralPath (Join-Path $Root 'docs\protocol.md') -Destination (Join-Path $Out 'docs\protocol.md')
Copy-Item -LiteralPath (Join-Path $Root 'models\README.md') -Destination (Join-Path $Out 'models\README.md')

$verifyScript = Join-Path $PSScriptRoot 'verify_windows_deps.ps1'
$verifyOutput = & $verifyScript -Dir $Out
foreach ($line in @($verifyOutput)) {
    Write-Log $line
}

Compress-Archive -Path $Out -DestinationPath $ZipPath -CompressionLevel Optimal
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLowerInvariant()
$shaLine = "$hash  $Name.zip`n"
[System.IO.File]::WriteAllText($ShaPath, $shaLine, [System.Text.UTF8Encoding]::new($false))

Write-Log "packaged $($crtDlls.Count) CRT DLL(s) from $CrtDir"
Write-Output $ZipPath
