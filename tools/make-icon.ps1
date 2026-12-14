# Build assets/framescale.ico from the logo picture.
# Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\make-icon.ps1
#
# Every size is stored as a plain bitmap, because rc.exe refuses PNG entries in
# an icon ("old DIB"). Small sizes matter: the taskbar and shortcuts read 16 and
# 32 pixels.

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root "assets\logo.png"
if (-not (Test-Path $src)) { $src = Join-Path $root "assets\logo.jpg" }
$ico = Join-Path $root "assets\framescale.ico"

$source = [System.Drawing.Image]::FromFile($src)
$sizes = @(256, 128, 64, 48, 32, 16)
$blobs = New-Object System.Collections.ArrayList

foreach ($size in $sizes) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.DrawImage($source, 0, 0, $size, $size)
    $g.Dispose()

    # A light fringe on the edge shows as a white outline on the desktop. Pull
    # the edge colour toward the dark of the logo, in proportion to the alpha.
    for ($y = 0; $y -lt $size; $y++) {
        for ($x = 0; $x -lt $size; $x++) {
            $p = $bmp.GetPixel($x, $y)
            if ($p.A -gt 0 -and $p.A -lt 250 -and ($p.R -gt 150 -or $p.G -gt 150 -or $p.B -gt 150)) {
                $k = (255 - $p.A) / 255.0
                $red = [int]($p.R * (1 - $k) + 14 * $k)
                $green = [int]($p.G * (1 - $k) + 18 * $k)
                $blue = [int]($p.B * (1 - $k) + 36 * $k)
                $bmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($p.A, $red, $green, $blue))
            }
        }
    }

    $rect = New-Object System.Drawing.Rectangle(0, 0, $size, $size)
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $pixels = New-Object byte[] ($data.Stride * $size)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $pixels, 0, $pixels.Length)
    $stride = $data.Stride
    $bmp.UnlockBits($data)
    $bmp.Dispose()

    $maskStride = [int]([Math]::Floor(($size + 31) / 32) * 4)
    $buffer = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter($buffer)
    $w.Write([UInt32]40)                      # header size
    $w.Write([Int32]$size)                    # width
    $w.Write([Int32]($size * 2))              # height: colours plus mask
    $w.Write([UInt16]1)                       # planes
    $w.Write([UInt16]32)                      # bits per pixel
    $w.Write([UInt32]0)                       # compression: none
    $w.Write([UInt32]($size * $size * 4))     # colour bytes
    $w.Write([Int32]0)                        # x pixels per metre
    $w.Write([Int32]0)                        # y pixels per metre
    $w.Write([UInt32]0)                       # colours used
    $w.Write([UInt32]0)                       # important colours
    for ($y = $size - 1; $y -ge 0; $y--) {    # rows go bottom-up
        $w.Write($pixels, $y * $stride, $size * 4)
    }
    # 1 bit per pixel, 1 = see-through. The window shell uses this mask for
    # the small shortcut icons, even when the bitmap already has alpha.
    # Without it the corners come out white.
    $mask = New-Object byte[] ($maskStride * $size)
    for ($m = 0; $m -lt $size; $m++) {
        $y = $size - 1 - $m
        $rowSrc = $y * $stride
        $rowMask = $m * $maskStride
        for ($x = 0; $x -lt $size; $x++) {
            if ($pixels[$rowSrc + $x * 4 + 3] -lt 128) {
                $byte = [int][Math]::Floor($x / 8)
                $mask[$rowMask + $byte] = $mask[$rowMask + $byte] -bor (0x80 -shr ($x % 8))
            }
        }
    }
    $w.Write($mask)
    $w.Flush()
    $bytes = $buffer.ToArray()
    $w.Dispose()
    $buffer.Dispose()
    [void]$blobs.Add($bytes)
}
$source.Dispose()

$out = New-Object System.IO.MemoryStream
$writer = New-Object System.IO.BinaryWriter($out)
$writer.Write([UInt16]0)                 # reserved
$writer.Write([UInt16]1)                 # type: icon
$writer.Write([UInt16]$sizes.Count)      # number of images
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $dim = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
    $writer.Write([Byte]$dim)            # width
    $writer.Write([Byte]$dim)            # height
    $writer.Write([Byte]0)               # palette colours
    $writer.Write([Byte]0)               # reserved
    $writer.Write([UInt16]1)             # planes
    $writer.Write([UInt16]32)            # bits per pixel
    $writer.Write([UInt32]$blobs[$i].Length)
    $writer.Write([UInt32]$offset)
    $offset += $blobs[$i].Length
}
for ($i = 0; $i -lt $sizes.Count; $i++) { $writer.Write($blobs[$i]) }
$writer.Flush()
[System.IO.File]::WriteAllBytes($ico, $out.ToArray())
$writer.Dispose()
$out.Dispose()

$check = [System.IO.File]::ReadAllBytes($ico)
$text = @()
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $pos = 6 + 16 * $i
    $len = [BitConverter]::ToUInt32($check, $pos + 8)
    $text += ("{0}px={1}o" -f $sizes[$i], $len)
}
Write-Output ("framescale.ico : {0} octets ({1})" -f (Get-Item $ico).Length, ($text -join ", "))
