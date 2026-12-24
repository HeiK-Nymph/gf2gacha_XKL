$ErrorActionPreference = 'Stop'
$flutterRoot = 'D:\Flutter'
$env:PATH = "$flutterRoot\sdk\bin;$env:PATH"
$env:PUB_CACHE = "$flutterRoot\pub"
$env:GRADLE_USER_HOME = "$flutterRoot\gradle"
$env:ANDROID_USER_HOME = "$flutterRoot\android-home"
if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$flutterRoot\android-sdk" }
$env:TEMP = $env:TMP = "$flutterRoot\temp"
New-Item -ItemType Directory -Path $env:TEMP -Force | Out-Null
$env:FLUTTER_SUPPRESS_ANALYTICS = 'true'
Set-Location -LiteralPath $PSScriptRoot
New-Item -ItemType Directory -Force -Path 'assets' | Out-Null
Copy-Item -LiteralPath '..\json\ssr.json' -Destination 'assets\ssr.json'
Copy-Item -LiteralPath '..\json\non_ssr.json' -Destination 'assets\non_ssr.json'
