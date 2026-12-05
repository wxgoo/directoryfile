Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$assets = Join-Path $root 'assets'
New-Item -ItemType Directory -Force -Path $assets | Out-Null

function New-ExplorerBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 256.0

    function RectF($x, $y, $w, $h) {
        return New-Object System.Drawing.RectangleF([single]($x * $s), [single]($y * $s), [single]($w * $s), [single]($h * $s))
    }
    function RoundPath($x, $y, $w, $h, $r) {
        $p = New-Object System.Drawing.Drawing2D.GraphicsPath
        $d = $r * 2 * $s
        $xx = $x * $s; $yy = $y * $s; $ww = $w * $s; $hh = $h * $s
        $p.AddArc($xx, $yy, $d, $d, 180, 90)
        $p.AddArc($xx + $ww - $d, $yy, $d, $d, 270, 90)
        $p.AddArc($xx + $ww - $d, $yy + $hh - $d, $d, $d, 0, 90)
        $p.AddArc($xx, $yy + $hh - $d, $d, $d, 90, 90)
        $p.CloseFigure()
        return $p
    }

    # Monitor stand and base, similar to the classic Windows Explorer icon.
    $stand = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 166, 177, 187))
    $g.FillRectangle($stand, (RectF 111 190 34 28))
    $basePath = RoundPath 82 211 92 20 6
    $g.FillPath($stand, $basePath)
    $stand.Dispose(); $basePath.Dispose()

    # Blue monitor body.
    $outerPath = RoundPath 20 25 216 174 13
    $outerBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush((RectF 20 25 216 174), [System.Drawing.Color]::FromArgb(255, 52, 103, 148), [System.Drawing.Color]::FromArgb(255, 24, 55, 88), 90)
    $g.FillPath($outerBrush, $outerPath)
    $outerPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 20, 44, 70), [Math]::Max(1.0, 2.0 * $s))
    $g.DrawPath($outerPen, $outerPath)
    $outerBrush.Dispose(); $outerPath.Dispose(); $outerPen.Dispose()

    $screenPath = RoundPath 31 37 194 143 6
    $screenBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush((RectF 31 37 194 143), [System.Drawing.Color]::FromArgb(255, 197, 229, 248), [System.Drawing.Color]::FromArgb(255, 102, 165, 211), 90)
    $g.FillPath($screenBrush, $screenPath)
    $screenBrush.Dispose(); $screenPath.Dispose()

    # Subtle screen shine.
    $shine = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(60, 255, 255, 255))
    $g.FillRectangle($shine, (RectF 38 43 180 31))
    $shine.Dispose()

    # Yellow folder in front of the monitor.
    $shadow = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(55, 0, 0, 0))
    $shadowPath = RoundPath 43 111 178 105 10
    $g.FillPath($shadow, $shadowPath)
    $shadow.Dispose(); $shadowPath.Dispose()

    $backPath = New-Object System.Drawing.Drawing2D.GraphicsPath
    $backPath.AddRectangle((RectF 45 101 73 25))
    $backPath.AddRectangle((RectF 45 113 174 91))
    $backBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 224, 154, 24))
    $g.FillPath($backBrush, $backPath)
    $backBrush.Dispose(); $backPath.Dispose()

    $frontPath = RoundPath 40 121 181 85 8
    $frontBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush((RectF 40 121 181 85), [System.Drawing.Color]::FromArgb(255, 255, 220, 102), [System.Drawing.Color]::FromArgb(255, 247, 178, 39), 90)
    $g.FillPath($frontBrush, $frontPath)
    $frontPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(255, 174, 112, 12), [Math]::Max(1.0, 1.6 * $s))
    $g.DrawPath($frontPen, $frontPath)
    $frontBrush.Dispose(); $frontPen.Dispose(); $frontPath.Dispose()

    $edge = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(150, 255, 244, 177), [Math]::Max(1.0, 1.4 * $s))
    $g.DrawLine($edge, [single](49 * $s), [single](130 * $s), [single](211 * $s), [single](130 * $s))
    $edge.Dispose()

    $g.Dispose()
    return $bmp
}

$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)
$bitmaps = @()
foreach ($size in $sizes) {
    $bmp = New-ExplorerBitmap $size
    $bitmaps += $bmp
    if ($size -eq 256) {
        $bmp.Save((Join-Path $assets 'directoryfile.png'), [System.Drawing.Imaging.ImageFormat]::Png)
    }
}

# ICO container with uncompressed 32-bit DIB entries. This is accepted by
# rc.exe and works on older Windows versions as well.
$icoPath = Join-Path $assets 'directoryfile.ico'
$fs = [System.IO.File]::Create($icoPath)
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$bitmaps.Count)
$dibs = New-Object 'System.Collections.Generic.List[byte[]]'
foreach ($bmp in $bitmaps) {
    # Let GDI produce the exact DIB representation rc.exe expects.
    $hicon = $bmp.GetHicon()
    $icon = [System.Drawing.Icon]::FromHandle($hicon)
    $ms = New-Object System.IO.MemoryStream
    $icon.Save($ms)
    $icoBytes = $ms.ToArray()
    $ms.Dispose()
    $imageLength = [BitConverter]::ToUInt32($icoBytes, 14)
    $imageOffset = [BitConverter]::ToUInt32($icoBytes, 18)
    $image = New-Object byte[] $imageLength
    [Array]::Copy($icoBytes, $imageOffset, $image, 0, $imageLength)
    $dibs.Add($image)
}
$offset = 6 + 16 * $bitmaps.Count
for ($i = 0; $i -lt $bitmaps.Count; $i++) {
    $size = $sizes[$i]
    $bw.Write([byte]$(if ($size -ge 256) { 0 } else { $size }))
    $bw.Write([byte]$(if ($size -ge 256) { 0 } else { $size }))
    $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$dibs[$i].Length)
    $bw.Write([uint32]$offset)
    $offset += $dibs[$i].Length
}
foreach ($dib in $dibs) { $bw.Write($dib) }
$bw.Flush(); $bw.Dispose(); $fs.Dispose()
foreach ($bmp in $bitmaps) { $bmp.Dispose() }
Write-Output "Created $icoPath"
