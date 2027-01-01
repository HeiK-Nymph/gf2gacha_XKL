param([string]$WebViewLib = 'dist\gf2gacha_XKL\_internal\webview\lib')
$ErrorActionPreference = 'Stop'
Push-Location "$PSScriptRoot\..\.."
try {
    $out = "$PWD\.runtime\rust-poc\beta1"
    $target = "$PWD\.runtime\rust-poc\target"
    $manifest = "$PSScriptRoot\Cargo.toml"
    cargo test --locked --target-dir $target --manifest-path $manifest
    if ($LASTEXITCODE) { throw 'Rust test failed' }
    cargo build --locked --release --target-dir $target --manifest-path $manifest
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    node "$PSScriptRoot\build.mjs" "$out\ui"
    if ($LASTEXITCODE) { throw 'Vue build failed' }
    Copy-Item "images\gacha" "$out\ui\images" -Recurse
    Get-ChildItem $PSScriptRoot -Filter '*.txt' | ForEach-Object {
        Get-Content $_.FullName -Encoding utf8 | Set-Content (Join-Path $out $_.Name) -Encoding utf8
    }
    Copy-Item "$target\release\gf2_probe.dll","$PSScriptRoot\bridge.js","$WebViewLib\runtimes\win-x64\native\WebView2Loader.dll" -Destination $out
    $core = 'Microsoft.Web.WebView2.Core.dll'
    $forms = 'Microsoft.Web.WebView2.WinForms.dll'
    Copy-Item "$WebViewLib\$core","$WebViewLib\$forms" -Destination $out
    & "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /codepage:65001 /win32icon:frontend/public/favicon.ico /r:System.IO.Compression.dll /platform:x64 /optimize+ "/out:$out\gf2gacha_XKL.exe" "/r:$out\$core" "/r:$out\$forms" "$PSScriptRoot\Host.cs" "$PSScriptRoot\Records.cs"
    if ($LASTEXITCODE) { throw 'Host compile failed' }
    $fixture = New-Item -ItemType Directory -Path "$target\smoke-$([guid]::NewGuid())"
    Copy-Item "$PSScriptRoot\sample.json" "$fixture\900001.json"
    & "$out\gf2gacha_XKL.exe" --smoke --records $fixture.FullName | Out-Host
    if ($LASTEXITCODE) { throw 'WebView smoke failed' }
    Compress-Archive -Path "$out\*" -DestinationPath "$out.zip" -Force
    Get-ChildItem $out -File -Recurse | Measure-Object Length -Sum | Select-Object Count,Sum
    Write-Output "ZIP bytes: $((Get-Item "$out.zip").Length)"
} finally { Pop-Location }
