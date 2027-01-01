param([Parameter(Mandatory=$true)][string]$Zip)
$ErrorActionPreference = 'Stop'
$info = Get-Content "$PSScriptRoot/build-info.json" -Raw -Encoding UTF8 | ConvertFrom-Json
$version = $info.version
$expectedBuild = [int]$info.build
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::OpenRead($Zip)
try {
    $entries = @($archive.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
    if ($entries.Count -ne 1 -or $entries[0] -ne 'gf2gacha_XKL/gf2gacha_XKL.exe') {
        throw "Unexpected single-file package entries: $($entries -join ', ')"
    }
} finally { $archive.Dispose() }
$dir = New-Item -ItemType Directory -Path "$PSScriptRoot\..\..\.runtime\native-verify-$([guid]::NewGuid())"
Expand-Archive -LiteralPath $Zip -DestinationPath $dir.FullName
$exe = Join-Path $dir.FullName 'gf2gacha_XKL\gf2gacha_XKL.exe'
$exeDir = Split-Path $exe
$files = @(Get-ChildItem $exeDir -Force | Select-Object -ExpandProperty Name)
if ($files.Count -ne 1 -or $files[0] -ne 'gf2gacha_XKL.exe') { throw "Package contains unexpected files: $($files -join ', ')" }
if ((Get-Item $exe).VersionInfo.ProductVersion -ne $version) { throw 'Incorrect version' }
if ((Get-Item $exe).VersionInfo.FileVersion -ne $version) { throw 'Incorrect file version' }
function Get-DesktopProxySnapshot {
    Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' |
        Select-Object ProxyEnable,ProxyOverride,ProxyServer,AutoConfigURL | ConvertTo-Json -Compress
}
$before = Get-DesktopProxySnapshot
foreach ($size in 1,50000,50000,50000) {
    $data = New-Item -ItemType Directory -Path "$dir\records $([char]0x8bb0)$([char]0x5f55) $([guid]::NewGuid())"
    $path = "$data\900001.json"
    $rows = for ($i=0;$i -lt $size;$i++) {
        $id = if ($i % 100 -eq 0) {1013} else {999}
        '{"item":'+$id+',"pool_id":1,"time":'+(1700000000-$i)+'}'
    }
    [IO.File]::WriteAllText($path,'{"character_pool":[{"data":{"list":['+($rows -join ',')+']}}]}')
    $hash = (Get-FileHash $path).Hash
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Hidden -ArgumentList @('--smoke',('"{0}"' -f $data.FullName),$size) -PassThru
    $handle = $process.Handle
    if (!$process.WaitForExit(32000)) { $process.Kill(); throw 'Timeout' }
    $watch.Stop()
    $result = Get-Content "$data\result.txt" -Raw
    if ($process.ExitCode -ne 0 -or $result -notlike 'smoke_pass*') {throw "UI failed: $result"}
    if ($hash -ne (Get-FileHash $path).Hash) {throw 'Sample changed'}
    Write-Output "PASS draws=$size start-through-exit=$($watch.ElapsedMilliseconds) ms"
}
if ($before -ne (Get-DesktopProxySnapshot)) {throw 'Proxy settings changed'}
Write-Output 'PASS system proxy unchanged'
$afterFiles = @(Get-ChildItem $exeDir -Force | Select-Object -ExpandProperty Name)
if ($afterFiles.Count -ne 1 -or $afterFiles[0] -ne 'gf2gacha_XKL.exe') {
    throw "Unexpected files beside single-file EXE after run: $($afterFiles -join ', ')"
}
Write-Output 'PASS single-file: no DLL or package.json beside EXE'
Write-Output "PASS package metadata: version=$version build=$expectedBuild"
