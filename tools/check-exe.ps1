# Show the icon and the version info embedded in framescale.exe.
# Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\check-exe.ps1 [path]

param([string]$Path)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class Ico {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern uint ExtractIconEx(string file, int index, IntPtr[] big, IntPtr[] small, uint count);
}
"@

if (-not $Path) {
    $root = Split-Path -Parent $PSScriptRoot
    $Path = Join-Path $root "target\release\framescale.exe"
}

if (-not (Test-Path $Path)) {
    Write-Output "introuvable : $Path"
    exit 1
}

$copy = Join-Path $env:TEMP ("fs-check-" + [Guid]::NewGuid().ToString("N") + ".exe")
Copy-Item $Path $copy -Force

$info = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($copy)
Write-Output ("fichier    : {0} ({1} octets)" -f $Path, (Get-Item $Path).Length)
Write-Output ("produit    : {0} {1}" -f $info.ProductName, $info.ProductVersion)
Write-Output ("description: {0}" -f $info.FileDescription)

$icon = [System.Drawing.Icon]::ExtractAssociatedIcon($copy)
if ($icon) {
    Write-Output ("icone      : {0}x{1}" -f $icon.Width, $icon.Height)
} else {
    Write-Output "icone      : aucune"
}

# The taskbar and the shortcuts ask the shell for 16 and 32 pixels.
Write-Output ("groupes    : {0}" -f [Ico]::ExtractIconEx($copy, -1, $null, $null, 0))
$big = New-Object IntPtr[] 1
$small = New-Object IntPtr[] 1
$got = [Ico]::ExtractIconEx($copy, 0, $big, $small, 1)
for ($i = 0; $i -lt [Math]::Min($got, 1); $i++) {
    $bmp = [System.Drawing.Icon]::FromHandle($big[$i]).ToBitmap()
    $smp = [System.Drawing.Icon]::FromHandle($small[$i]).ToBitmap()
    Write-Output ("shell      : grande {0}x{1}, petite {2}x{3}" -f $bmp.Width, $bmp.Height, $smp.Width, $smp.Height)
    $bmp.Dispose()
    $smp.Dispose()
}

Remove-Item $copy -Force
