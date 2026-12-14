# Start the program, ask its window for its icons, then close it.
# Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\check-taskbar-icon.ps1

Add-Type @"
using System;
using System.Runtime.InteropServices;
public class W32 {
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr p);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    public delegate bool EnumProc(IntPtr h, IntPtr p);
}
"@

$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target\release\framescale.exe"
if (-not (Test-Path $exe)) { Write-Output "absent : $exe"; exit 1 }

$proc = Start-Process -FilePath $exe -PassThru
$found = [IntPtr]::Zero
for ($try = 0; $try -lt 40 -and $found -eq [IntPtr]::Zero; $try++) {
    Start-Sleep -Milliseconds 250
    $script:found = [IntPtr]::Zero
    $target = $proc.Id
    $cb = [W32+EnumProc]{
        param($h, $p)
        $wpid = 0
        [void][W32]::GetWindowThreadProcessId($h, [ref]$wpid)
        if ($wpid -eq $target -and [W32]::IsWindowVisible($h)) { $script:found = $h; return $false }
        return $true
    }
    [void][W32]::EnumWindows($cb, [IntPtr]::Zero)
    $found = $script:found
}

if ($found -eq [IntPtr]::Zero) {
    Write-Output "aucune fenetre trouvee"
} else {
    $big = [W32]::SendMessage($found, 0x007F, [IntPtr]1, [IntPtr]::Zero)   # WM_GETICON, ICON_BIG
    $small = [W32]::SendMessage($found, 0x007F, [IntPtr]0, [IntPtr]::Zero) # WM_GETICON, ICON_SMALL
    Write-Output ("fenetre 0x{0:X} : grande icone={1}, petite icone={2}" -f $found.ToInt64(), $big, $small)
}

Start-Sleep -Milliseconds 300
if (-not $proc.HasExited) { $proc.Kill(); $proc.WaitForExit(3000) }
Write-Output "programme ferme"
