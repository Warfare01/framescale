# Turn the white corners of assets/logo.jpg into transparency.
# Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\clean-logo.ps1
# Input : assets/logo.jpg (1024 px, white around the rounded square)
# Output: assets/logo.png (512 px, transparent around the rounded square)

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root "assets\logo.jpg"
$dst = Join-Path $root "assets\logo.png"

$size = 512
$source = [System.Drawing.Image]::FromFile($src)
$bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
$g.Clear([System.Drawing.Color]::Transparent)
$g.DrawImage($source, 0, 0, $size, $size)
$g.Dispose()
$source.Dispose()

# White outside the mark becomes transparent. A light fringe fades instead of
# turning into a hard edge, so the rounded corners stay smooth.
$rect = New-Object System.Drawing.Rectangle(0, 0, $size, $size)
$data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadWrite, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$bytes = New-Object byte[] ($data.Stride * $size)
[System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)

$full = 248   # at or above this, the pixel is white
$fade = 200   # from here to $full, alpha goes down smoothly
$cleared = 0
for ($y = 0; $y -lt $size; $y++) {
    $row = $y * $data.Stride
    for ($x = 0; $x -lt $size; $x++) {
        $i = $row + $x * 4
        $b = $bytes[$i]
        $gch = $bytes[$i + 1]
        $r = $bytes[$i + 2]
        $min = [Math]::Min($r, [Math]::Min($gch, $b))
        if ($min -ge $full) {
            $bytes[$i + 3] = 0
            $cleared++
        } elseif ($min -ge $fade) {
            $bytes[$i + 3] = [byte](255 * ($full - $min) / ($full - $fade))
            $cleared++
        }
    }
}

[System.Runtime.InteropServices.Marshal]::Copy($bytes, 0, $data.Scan0, $bytes.Length)
$bmp.UnlockBits($data)
$bmp.Save($dst, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()

Write-Output ("logo.png : {0} px, {1} pixels eclaircis, {2} octets" -f $size, $cleared, (Get-Item $dst).Length)
