# Build assets/logo.png and assets/framescale.ico from assets/logo.jpg.
# Usage: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\make-icon.ps1

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
# Prefer the cleaned PNG, which has transparent corners; fall back to the JPEG.
$src = Join-Path $root "assets\logo.png"
if (-not (Test-Path $src)) { $src = Join-Path $root "assets\logo.jpg" }
$png = Join-Path $root "assets\logo.png"
$ico = Join-Path $root "assets\framescale.ico"

$source = [System.Drawing.Image]::FromFile($src)

function Resize-To {
    param([System.Drawing.Image]$image, [int]$size)
    $bmp = New-Object System.Drawing.Bitmap($size, $size)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.DrawImage($image, 0, 0, $size, $size)
    $g.Dispose()
    return $bmp
}

# Store logo: 512 px PNG.
$big = Resize-To $source 512
$big.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
$big.Dispose()

# Icon: one PNG image per size, packed into a single .ico container.
$sizes = @(256, 128, 64, 48, 32, 16)
$blobs = @()
foreach ($size in $sizes) {
    $bmp = Resize-To $source $size
    $stream = New-Object System.IO.MemoryStream
    $bmp.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $blobs += , $stream.ToArray()
    $stream.Dispose()
    $bmp.Dispose()
}
$source.Dispose()

$out = New-Object System.IO.MemoryStream
$writer = New-Object System.IO.BinaryWriter($out)
$writer.Write([UInt16]0)            # reserved
$writer.Write([UInt16]1)            # type: icon
$writer.Write([UInt16]$sizes.Count) # number of images
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $size = $sizes[$i]
    $dim = if ($size -ge 256) { 0 } else { $size }
    $writer.Write([Byte]$dim)   # width
    $writer.Write([Byte]$dim)   # height
    $writer.Write([Byte]0)      # palette
    $writer.Write([Byte]0)      # reserved
    $writer.Write([UInt16]1)    # colour planes
    $writer.Write([UInt16]32)   # bits per pixel
    $writer.Write([UInt32]$blobs[$i].Length)
    $writer.Write([UInt32]$offset)
    $offset += $blobs[$i].Length
}
foreach ($blob in $blobs) { $writer.Write($blob) }
$writer.Flush()
[System.IO.File]::WriteAllBytes($ico, $out.ToArray())
$writer.Dispose()
$out.Dispose()

Write-Output ("logo.png {0} octets, framescale.ico {1} octets" -f (Get-Item $png).Length, (Get-Item $ico).Length)
