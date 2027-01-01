$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot\..\.."
try {
    if (Test-Path .runtime/rust-poc/env.ps1) { . .runtime/rust-poc/env.ps1 }
    $env:CARGO_TARGET_DIR="$PWD\.runtime\native-gnu"
    $env:PATH="$PWD\.runtime\native-bin;$PWD\.runtime\native-tools\ziglang;$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-gnu\bin;$env:PATH"
    New-Item -ItemType Directory -Force .runtime/native-bin | Out-Null
    node prototypes/pc-native/build.mjs
    if ($LASTEXITCODE) {throw 'Vue build failed'}
    rustc prototypes/pc-native/dlltool.rs -o .runtime/native-bin/dlltool.exe
    if ($LASTEXITCODE) {throw 'dlltool build failed'}
    rustc prototypes/pc-native/zigcc.rs -o .runtime/native-bin/zigcc.exe
    if ($LASTEXITCODE) {throw 'zigcc build failed'}
    $env:CC_x86_64_pc_windows_gnu = "$PWD\.runtime\native-bin\zigcc.exe"
    $env:AR_x86_64_pc_windows_gnu = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-gnu\bin\llvm-ar.exe"
    zig.exe rc -- prototypes/pc-native/app.rc .runtime/native-bin/app.res
    if ($LASTEXITCODE) {throw 'Resource build failed'}
    $manifest = "$PSScriptRoot\Cargo.toml"
    cargo rustc --locked --release --manifest-path $manifest -- -Clinker=rust-lld "-Clinker-flavor=ld.lld" "-Clink-arg=$PWD\.runtime\native-bin\app.res"
    if ($LASTEXITCODE) {throw 'Rust build failed'}
    $info = Get-Content "$PSScriptRoot/build-info.json" -Raw -Encoding UTF8 | ConvertFrom-Json
    $versionText = $info.version
    $channel = $info.channel
    $buildNumber = [int]$info.build
    $builtExe = "$env:CARGO_TARGET_DIR\release\gf2gacha_XKL.exe"
    $imports = (& llvm-readobj --coff-imports $builtExe 2>&1) -join "`n"
    if ($LASTEXITCODE) { throw 'Import inspection failed' }
    if ($imports -match '(?i)WebView2Loader\.dll') { throw 'EXE still imports WebView2Loader.dll' }
    $out = New-Item -ItemType Directory -Path ".runtime\native-stage-$([guid]::NewGuid())\gf2gacha_XKL"
    Copy-Item $builtExe $out.FullName
    $zip = Join-Path $out.Parent.FullName 'native.zip'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [System.IO.Compression.ZipFile]::Open($zip, 'Create')
    try {
        $entry = $archive.CreateEntry('gf2gacha_XKL/gf2gacha_XKL.exe', [System.IO.Compression.CompressionLevel]::Optimal)
        $entry.LastWriteTime = [DateTimeOffset]::new(2027, 1, 2, 0, 0, 0, [TimeSpan]::Zero)
        $inputStream = [System.IO.File]::OpenRead($builtExe)
        $outputStream = $entry.Open()
        try { $inputStream.CopyTo($outputStream) } finally { $outputStream.Dispose(); $inputStream.Dispose() }
    } finally { $archive.Dispose() }
    cargo rustc --tests --locked --profile release --manifest-path $manifest -- -Clinker=rust-lld "-Clinker-flavor=ld.lld"
    if ($LASTEXITCODE) {throw 'Test compilation failed'}
    $test = Get-ChildItem "$env:CARGO_TARGET_DIR\release\build\gf2gacha_XKL" -Recurse -Filter 'gf2gacha_XKL-*.exe' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    & $test.FullName | Out-Host
    if ($LASTEXITCODE) {throw 'Tests failed'}
    & "$PSScriptRoot\verify.ps1" -Zip $zip
    Write-Output "Verified: $zip"
    Write-Output "Version: $versionText channel=$channel build=$buildNumber"
} finally {Pop-Location}
