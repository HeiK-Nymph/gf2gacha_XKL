$ErrorActionPreference = 'Stop'
$work = Join-Path $PSScriptRoot "..\..\.runtime\rust-poc\verify-$([guid]::NewGuid())"
$old = New-Item -ItemType Directory -Path "$work\old\_internal\records"
$target = New-Item -ItemType Directory -Path "$work\docs\records"
Expand-Archive "$PSScriptRoot\..\..\.runtime\rust-poc\beta1.zip" "$work\app"
$env:PATH="$work\app;$env:PATH"
Add-Type -AssemblyName System.IO.Compression
$assembly=[Reflection.Assembly]::LoadFrom((Resolve-Path "$work\app\gf2gacha_XKL.exe").Path)
$type=$assembly.GetType('Records',$true)
$sample=Join-Path $PSScriptRoot 'sample.json'
Copy-Item $sample "$old\900001.json"
Copy-Item $sample "$old\900002.json"
Set-Content "$old\900003.json" '{' -Encoding ascii
Set-Content "$target\900002.json" '{"character_pool":[]}' -Encoding ascii
$original=(Get-FileHash "$target\900002.json").Hash
$oldHashes=(Get-FileHash "$old\*.json").Hash -join ','
foreach ($i in 1..2) {
    $report=$type.GetMethod('Import').Invoke($null,@("$work\old",$target.FullName))
    Write-Output $report
    if ((Get-FileHash "$target\900002.json").Hash -ne $original -or
        (Get-FileHash "$target\900001.json").Hash -ne (Get-FileHash $sample).Hash -or
        (Test-Path "$target\900003.json") -or ((Get-FileHash "$old\*.json").Hash -join ',') -ne $oldHashes) { throw 'Import mismatch' }
}
$hash=(Get-FileHash $sample).Hash
Copy-Item $sample "$target\.xkl-900004.$hash.$([guid]::NewGuid().ToString('N')).part"
Set-Content "$target\.xkl-900005.$hash.$([guid]::NewGuid().ToString('N')).part" '{' -Encoding ascii
$type.GetMethod('Recover').Invoke($null,@($target.FullName))
if ((Get-FileHash "$target\900004.json").Hash -ne $hash -or (Test-Path "$target\900005.json")) { throw 'Recovery failed' }
if ($type.GetMethod('Backup').Invoke($null,@($target.FullName,"$work\backup.zip")) -ne 3) { throw 'Backup failed' }
Expand-Archive "$work\backup.zip" "$work\restored"
if (((Get-FileHash "$target\*.json").Hash -join ',') -ne ((Get-FileHash "$work\restored\*.json").Hash -join ',')) { throw 'Backup mismatch' }
$proxy='HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
function Get-ProbeProxySnapshot {
    Get-ItemProperty $proxy | Select-Object ProxyEnable,ProxyServer,ProxyOverride,AutoConfigURL | ConvertTo-Json -Compress
}
$before=Get-ProbeProxySnapshot
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class BetaWindow {
    delegate bool Callback(IntPtr h,IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback f,IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
    public static bool Close(uint pid,string path) {
        bool ok=false;
        EnumWindows(delegate(IntPtr h,IntPtr unused){
            uint owner;
            GetWindowThreadProcessId(h,out owner);
            if(owner!=pid) return true;
            var title=new StringBuilder(1024);
            GetWindowText(h,title,1024);
            if(!title.ToString().EndsWith(path)) return true;
            ok=PostMessage(h,16,IntPtr.Zero,IntPtr.Zero);
            return false;
        },IntPtr.Zero);
        return ok;
    }
}
'@
$exe="$work\app\gf2gacha_XKL.exe"
$proc=Start-Process $exe -ArgumentList @('--records',('"{0}"' -f "$work\restored")) -PassThru -WindowStyle Hidden
try {
    $handle=$proc.Handle
    Start-Sleep -Seconds 4
    $proc.Refresh()
    if ($proc.HasExited -or !$proc.Responding) { throw 'Window did not start' }
    if (![BetaWindow]::Close($proc.Id,'restored')) { throw 'No ready window' }
    if (!$proc.WaitForExit(8000) -or $proc.ExitCode -ne 0) { throw "Unclean exit exited=$($proc.HasExited) code=$($proc.ExitCode)" }
} finally { if (!$proc.HasExited) { $proc.Kill() } }
if ($before -ne (Get-ProbeProxySnapshot)) { throw 'System proxy changed' }
Write-Output 'PASS migration, repeat, conflict, malformed, interrupted staging, backup restore, window and proxy'
