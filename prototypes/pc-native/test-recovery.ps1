param([string]$Exe)
$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot\..\.."
try {
    if (-not $Exe) { $Exe = Join-Path $PWD '.runtime\native-gnu\release\gf2gacha_XKL.exe' }
    $python = if ($env:PYTHON) { $env:PYTHON } else { 'python' }
    & $python tools/test_native_recovery.py --exe $Exe
    if ($LASTEXITCODE) { throw 'native recovery tests failed' }
} finally { Pop-Location }
