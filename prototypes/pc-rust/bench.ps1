param([ValidateRange(1,20)][int]$Runs=5)
$ErrorActionPreference = 'Stop'
$work = Join-Path $PSScriptRoot "..\..\.runtime\rust-poc\bench-$([guid]::NewGuid())"
$dir = New-Item -ItemType Directory -Path "$work\records test $([char]0x8bb0)$([char]0x5f55)"
Expand-Archive "$PSScriptRoot\..\..\.runtime\rust-poc\beta1.zip" "$work\app"
Copy-Item "$PSScriptRoot\sample.json" "$dir\900001.json"
Set-Content "$dir\900003.json" '{"bad":' -Encoding ascii
$pages = foreach ($page in 0..499) {
    $rows = foreach ($row in 0..99) {
        $item = if ($row -eq 0) { 1013 } else { 999 }
        '{"item":' + $item + ',"pool_id":1,"time":' + (1700000000 - 100*$page - $row) + '}'
    }
    '{"data":{"list":[' + ($rows -join ',') + ']}}'
}
[IO.File]::WriteAllText("$dir\900002.json", '{"character_pool":[' + ($pages -join ',') + ']}')
$before = (Get-FileHash "$dir\*.json").Hash -join ','
Write-Output "bytes=$((Get-Item "$dir\900002.json").Length)"
1..$Runs | ForEach-Object {
    & "$work\app\gf2gacha_XKL.exe" --smoke --bench --records $dir.FullName | Out-Host
    if ($LASTEXITCODE) { throw 'Benchmark failed' }
}
if ($before -ne ((Get-FileHash "$dir\*.json").Hash -join ',')) { throw 'Records changed' }
Write-Output 'Hashes unchanged'
