#!/usr/bin/env pwsh
# Verify that every non-system DLL imported by each PE file in a package
# directory is shipped next to it. Exits non-zero on missing imports.

param(
    [Parameter(Mandatory = $true)]
    [string]$Dir
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if (-not (Test-Path -LiteralPath $Dir -PathType Container)) {
    throw "not a directory: $Dir"
}
$Dir = (Resolve-Path -LiteralPath $Dir).Path

$SystemDlls = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$KnownSystemDlls = @(
    'kernel32.dll', 'kernelbase.dll', 'ntdll.dll', 'advapi32.dll', 'user32.dll',
    'gdi32.dll', 'win32u.dll', 'ole32.dll', 'oleaut32.dll', 'shell32.dll',
    'shlwapi.dll', 'ws2_32.dll', 'mswsock.dll', 'crypt32.dll', 'bcrypt.dll',
    'bcryptprimitives.dll', 'secur32.dll', 'setupapi.dll', 'cfgmgr32.dll',
    'dbghelp.dll', 'dxgi.dll', 'd3d11.dll', 'd3d12.dll', 'dcomp.dll',
    'iphlpapi.dll', 'userenv.dll', 'wtsapi32.dll', 'psapi.dll', 'version.dll',
    'rpcrt4.dll', 'comdlg32.dll', 'comctl32.dll', 'uxtheme.dll', 'dwmapi.dll',
    'mpr.dll', 'netapi32.dll', 'sspicli.dll', 'winmm.dll', 'imm32.dll',
    'oleacc.dll', 'propsys.dll', 'powrprof.dll', 'ncrypt.dll', 'wintrust.dll',
    'gdiplus.dll', 'wldap32.dll', 'normaliz.dll', 'dnsapi.dll', 'winhttp.dll',
    'wininet.dll', 'urlmon.dll', 'shcore.dll', 'dwrite.dll', 'd2d1.dll',
    'ucrtbase.dll'
)
foreach ($dll in $KnownSystemDlls) {
    [void]$SystemDlls.Add($dll)
}
$SystemPrefixes = @('api-ms-win-', 'ext-ms-win-')

function Read-PeImports {
    param([Parameter(Mandatory = $true)][string]$Path)

    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 64) {
        throw "file is too small to be a PE image: $Path"
    }
    if ($bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "missing MZ header: $Path"
    }
    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -lt 0 -or $peOffset + 24 -gt $bytes.Length) {
        throw "invalid PE header offset: $Path"
    }
    if ($bytes[$peOffset] -ne 0x50 -or $bytes[$peOffset + 1] -ne 0x45 -or
        $bytes[$peOffset + 2] -ne 0 -or $bytes[$peOffset + 3] -ne 0) {
        throw "missing PE signature: $Path"
    }
    $numberOfSections = [BitConverter]::ToUInt16($bytes, $peOffset + 6)
    $sizeOfOptional = [BitConverter]::ToUInt16($bytes, $peOffset + 20)
    $optionalStart = $peOffset + 24
    $magic = [BitConverter]::ToUInt16($bytes, $optionalStart)
    if ($magic -eq 0x20B) {
        $dataDirectoryStart = $optionalStart + 112
    } elseif ($magic -eq 0x10B) {
        $dataDirectoryStart = $optionalStart + 96
    } else {
        throw ("unsupported PE optional header magic 0x{0:X}: {1}" -f $magic, $Path)
    }
    if ($dataDirectoryStart + 24 -gt $bytes.Length) {
        throw "truncated optional header: $Path"
    }

    $importRva = [BitConverter]::ToUInt32($bytes, $dataDirectoryStart + 8)
    if ($importRva -eq 0) {
        return @()
    }

    $sectionStart = $optionalStart + $sizeOfOptional
    $sections = @()
    for ($i = 0; $i -lt $numberOfSections; $i++) {
        $s = $sectionStart + $i * 40
        if ($s + 40 -gt $bytes.Length) {
            throw "truncated section table: $Path"
        }
        $sections += [pscustomobject]@{
            VirtualAddress = [BitConverter]::ToUInt32($bytes, $s + 12)
            VirtualSize = [BitConverter]::ToUInt32($bytes, $s + 8)
            SizeOfRawData = [BitConverter]::ToUInt32($bytes, $s + 16)
            PointerToRawData = [BitConverter]::ToUInt32($bytes, $s + 20)
        }
    }

    function Convert-RvaToOffset {
        param([uint32]$Rva)
        foreach ($section in $sections) {
            $span = [Math]::Max([uint32]$section.VirtualSize, [uint32]$section.SizeOfRawData)
            $start = [uint32]$section.VirtualAddress
            if ($Rva -ge $start -and $Rva -lt ($start + $span)) {
                return [int]($Rva - $start + [uint32]$section.PointerToRawData)
            }
        }
        throw ("RVA 0x{0:X} is outside all sections: {1}" -f $Rva, $Path)
    }

    $offset = Convert-RvaToOffset $importRva
    $imports = New-Object System.Collections.Generic.List[string]
    while ($offset + 20 -le $bytes.Length) {
        $originalFirstThunk = [BitConverter]::ToUInt32($bytes, $offset)
        $nameRva = [BitConverter]::ToUInt32($bytes, $offset + 12)
        $firstThunk = [BitConverter]::ToUInt32($bytes, $offset + 16)
        if ($nameRva -eq 0 -and $firstThunk -eq 0 -and $originalFirstThunk -eq 0) {
            break
        }
        if ($nameRva -eq 0) {
            throw "import descriptor has no name RVA: $Path"
        }
        $nameOffset = Convert-RvaToOffset $nameRva
        if ($nameOffset -lt 0 -or $nameOffset -ge $bytes.Length) {
            throw "import name offset is out of range: $Path"
        }
        $end = $nameOffset
        while ($end -lt $bytes.Length -and $bytes[$end] -ne 0) {
            $end++
        }
        if ($end -ge $bytes.Length) {
            throw "unterminated import name: $Path"
        }
        $imports.Add([Text.Encoding]::ASCII.GetString($bytes, $nameOffset, $end - $nameOffset))
        $offset += 20
    }
    return $imports
}

$files = @(Get-ChildItem -LiteralPath $Dir -File | Where-Object { $_.Extension -in '.exe', '.dll' })
if ($files.Count -eq 0) {
    throw "no .exe or .dll files found in $Dir"
}
foreach ($required in @('rapidocr-rs.exe', 'onnxruntime.dll', 'onnxruntime_providers_shared.dll')) {
    if (-not (Test-Path -LiteralPath (Join-Path $Dir $required) -PathType Leaf)) {
        throw "missing required file: $required"
    }
}

$present = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
foreach ($file in $files) {
    [void]$present.Add($file.Name)
}

$missing = New-Object System.Collections.Generic.List[string]
$scanned = 0
foreach ($file in $files) {
    $imports = Read-PeImports -Path $file.FullName
    $scanned++
    foreach ($dll in $imports) {
        $lower = $dll.ToLowerInvariant()
        $isSystem = $SystemDlls.Contains($dll)
        if (-not $isSystem) {
            foreach ($prefix in $SystemPrefixes) {
                if ($lower.StartsWith($prefix)) {
                    $isSystem = $true
                    break
                }
            }
        }
        if (-not $isSystem -and -not $present.Contains($dll)) {
            $missing.Add("$($file.Name) imports $dll")
        }
    }
}

if ($missing.Count -gt 0) {
    $unique = @($missing | Sort-Object -Unique)
    foreach ($entry in $unique) {
        [Console]::Error.WriteLine("missing bundled DLL: $entry")
    }
    throw "package dependency verification failed: $($unique.Count) missing import(s)"
}

Write-Output "verified $scanned PE file(s) in $Dir; all non-system DLL imports are bundled"
