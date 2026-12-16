# Builds assets/promo.png: one picture that explains FrameScale for an English post.
# Inputs: assets/logo.png and assets/screenshot-app-en.png.
# Run: powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\make-promo.ps1
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$logo = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\logo.png'))
$shot = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\screenshot-app-en.png'))
$out = Join-Path $root 'assets\promo.png'

$W = 1600
$H = 1200
$M = 56
$R = $W - $M

function Col([string]$hex) { [System.Drawing.ColorTranslator]::FromHtml($hex) }
function Fnt([string]$name, [float]$size, [bool]$bold = $false) {
    $style = if ($bold) { [System.Drawing.FontStyle]::Bold } else { [System.Drawing.FontStyle]::Regular }
    New-Object System.Drawing.Font($name, $size, $style, [System.Drawing.GraphicsUnit]::Pixel)
}
function RoundPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return $p
}

$bmp = New-Object System.Drawing.Bitmap $W, $H
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
$g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit

$fmt = [System.Drawing.StringFormat]::GenericTypographic.Clone()
$fmt.FormatFlags = $fmt.FormatFlags -bor [System.Drawing.StringFormatFlags]::MeasureTrailingSpaces

$mint = Col '#6EE7B7'
$text = Col '#F1F5FA'
$dim = Col '#B9C6D6'

function TW([string]$t, $f) {
    $g.MeasureString($t, $f, (New-Object System.Drawing.PointF(0, 0)), $fmt).Width
}
function TH([string]$t, $f) {
    $g.MeasureString($t, $f, (New-Object System.Drawing.PointF(0, 0)), $fmt).Height
}
function Txt([string]$t, $f, $color, [float]$x, [float]$y) {
    $b = New-Object System.Drawing.SolidBrush $color
    $g.DrawString($t, $f, $b, $x, $y, $fmt)
    $b.Dispose()
}
function FillRound([float]$x, [float]$y, [float]$w, [float]$h, [float]$r, $color) {
    $p = RoundPath $x $y $w $h $r
    $b = New-Object System.Drawing.SolidBrush $color
    $g.FillPath($b, $p)
    $b.Dispose()
    $p.Dispose()
}
function StrokeRound([float]$x, [float]$y, [float]$w, [float]$h, [float]$r, $color, [float]$width) {
    $p = RoundPath $x $y $w $h $r
    $pen = New-Object System.Drawing.Pen $color, $width
    $g.DrawPath($pen, $p)
    $pen.Dispose()
    $p.Dispose()
}

# Background: dark vertical gradient.
$rect = New-Object System.Drawing.Rectangle 0, 0, $W, $H
$bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, (Col '#0B111B'), (Col '#0E1726'), ([single]90)
$g.FillRectangle($bg, $rect)
$bg.Dispose()

# Header.
$g.DrawImage($logo, $M, 42, 108, 108)
$fTitle = Fnt 'Segoe UI' 66 $true
$fTag = Fnt 'Segoe UI' 27
Txt 'FrameScale' $fTitle $text 184 40
Txt 'Turn a windowed game into a sharp, borderless fullscreen game.' $fTag (Col '#B6C4D6') 188 132

$dotChar = [string][char]0x00B7
$dash = [string][char]0x2014
$fBadge = Fnt 'Segoe UI' 19 $true
$badgeText = "FREE $dotChar OPEN SOURCE $dotChar WINDOWS"
$bw = [math]::Round((TW $badgeText $fBadge) + 44)
$bx = $R - $bw
$by = 78
FillRound $bx $by $bw 44 22 $mint
Txt $badgeText $fBadge (Col '#0B111B') ($bx + 22) ($by + 11)

$divPen = New-Object System.Drawing.Pen (Col '#1F2D40'), ([single]2)
$g.DrawLine($divPen, $M, 196, $R, 196)
$divPen.Dispose()

# Left: real screenshot of the app, clipped to a rounded card.
$sx = $M
$sy = 226
$sw = 640
$sh = 560
$clip = RoundPath $sx $sy $sw $sh 18
$g.SetClip($clip)
$g.DrawImage($shot, $sx, $sy, $sw, $sh)
$g.ResetClip()
$clip.Dispose()
StrokeRound $sx $sy $sw $sh 18 (Col '#2C3B50') ([single]2)

# Three-step strip under the screenshot.
$fNum = Fnt 'Segoe UI' 24 $true
$fStep = Fnt 'Segoe UI' 21 $true
$steps = @('Pick window', 'Pick preset', 'Press Start')
$chipW = 204
$chipH = 56
$gap = 14
$cy = 808
for ($i = 0; $i -lt 3; $i++) {
    $cx = $M + $i * ($chipW + $gap)
    FillRound $cx $cy $chipW $chipH 14 (Col '#121D2C')
    StrokeRound $cx $cy $chipW $chipH 14 (Col '#2B3D55') ([single]2)
    $num = "$($i + 1)"
    Txt $num $fNum $mint ($cx + 18) ($cy + 13)
    $nx = $cx + 18 + (TW $num $fNum) + 10
    Txt $steps[$i] $fStep $text $nx ($cy + 16)
}

# "Try it without a game" line.
$fTry = Fnt 'Segoe UI' 20
$fCmd = Fnt 'Consolas' 19
$tryA = 'Test it without a game:  '
$tryB = 'framescale.exe --demo'
$tw = (TW $tryA $fTry) + (TW $tryB $fCmd)
$tx = $M + ($sw - $tw) / 2
Txt $tryA $fTry (Col '#8FA1B6') $tx 884
Txt $tryB $fCmd $mint ($tx + (TW $tryA $fTry)) 885

# Right column: what it does.
$rx = 730
$dotBrush = New-Object System.Drawing.SolidBrush $mint
$fHead = Fnt 'Segoe UI' 23 $true
$g.FillRectangle($dotBrush, $rx, 232, 12, 12)
Txt 'WHAT IT DOES' $fHead $mint ($rx + 22) 226

$fLead = Fnt 'Segoe UI' 27 $true
$fRest = Fnt 'Segoe UI' 27
$items = @(
    @('Borderless fullscreen', "$dash for any windowed game"),
    @('8 upscaling filters', "$dash FSR 1, CAS, NIS, Lanczos2, xBR..."),
    @('Frame generation', "$dash experimental: smooths low frame rates"),
    @('In-game FPS panel', "$dash real FPS, generated FPS, graph"),
    @('10 presets', "$dash plus a saved profile for each game"),
    @('4 languages', "$dash English, French, Spanish, German"),
    @('Light', "$dash about 100 MB of RAM, no extra driver")
)
$rowY = 276
$rowH = 52
$textX = 764
for ($i = 0; $i -lt $items.Count; $i++) {
    $y = $rowY + $i * $rowH
    $g.FillEllipse($dotBrush, 735, $y + 15, 8, 8)
    $lead = $items[$i][0]
    $rest = $items[$i][1]
    $lw = TW $lead $fLead
    Txt $lead $fLead $text $textX $y
    Txt $rest $fRest $dim ($textX + $lw + 9) $y
}

# Right column: good to know.
$g.FillRectangle($dotBrush, $rx, 668, 12, 12)
Txt 'GOOD TO KNOW' $fHead $mint ($rx + 22) 662
$fNote = Fnt 'Segoe UI' 22
$notes = @(
    'Put the game in windowed mode first.',
    'Exclusive fullscreen games cannot be captured.',
    'Frame generation is experimental (simple blend, no motion model).',
    'No game injection: it only captures the game window.',
    'Free and open source software, GPL-3.0.'
)
$noteY = 710
for ($i = 0; $i -lt $notes.Count; $i++) {
    $y = $noteY + $i * 39
    $g.FillEllipse($dotBrush, 735, $y + 11, 6, 6)
    Txt $notes[$i] $fNote (Col '#A9B7C6') 756 $y
}
$dotBrush.Dispose()

# Bottom band: hotkeys.
$bandX = $M
$bandY = 948
$bandW = $R - $M
$bandH = 132
FillRound $bandX $bandY $bandW $bandH 18 (Col '#111B29')
StrokeRound $bandX $bandY $bandW $bandH 18 (Col '#24354B') ([single]2)

$keys = @(
    @('Ctrl+Alt+S', 'Start / stop'),
    @('Ctrl+Alt+O', 'Show FPS panel'),
    @('Ctrl+Alt+P', 'Next preset'),
    @('Ctrl+Alt+B', 'Borderless on/off')
)
$fKey = Fnt 'Consolas' 21 $true
$fLabel = Fnt 'Segoe UI' 21
$quarter = $bandW / 4
$chipH2 = 46
$keyY = $bandY + ($bandH - $chipH2) / 2
for ($i = 0; $i -lt 4; $i++) {
    $key = $keys[$i][0]
    $label = $keys[$i][1]
    $kw = [math]::Round((TW $key $fKey) + 34)
    $lw = TW $label $fLabel
    $groupW = $kw + 14 + $lw
    $gx = $bandX + $i * $quarter + ($quarter - $groupW) / 2
    FillRound $gx $keyY $kw $chipH2 10 (Col '#1A2A3D')
    StrokeRound $gx $keyY $kw $chipH2 10 (Col '#3A567A') ([single]2)
    Txt $key $fKey (Col '#EAF1F9') ($gx + 17) ($keyY + 12)
    Txt $label $fLabel (Col '#D3DDE9') ($gx + $kw + 14) ($keyY + 13)
}

# Footer: download link on the left, licence on the right.
$fDl = Fnt 'Segoe UI' 23 $true
$fLink = Fnt 'Segoe UI' 24 $true
$fFoot = Fnt 'Segoe UI' 19
$dl = 'Download free:'
$link = 'github.com/Warfare01/framescale/releases'
$fy = 1108
Txt $dl $fDl (Col '#C7D2E0') $M $fy
Txt $link $fLink $mint ($M + (TW $dl $fDl) + 12) ($fy - 1)
$foot = "GPL-3.0  $dotChar  Not affiliated with Lossless Scaling, AMD or NVIDIA"
Txt $foot $fFoot (Col '#8496AC') ($R - (TW $foot $fFoot)) ($fy + 3)

$g.Dispose()
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
$logo.Dispose()
$shot.Dispose()
Write-Output "image: $out (${W}x${H})"
