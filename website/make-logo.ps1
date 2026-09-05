# 微客AI V-LOGO 全套资产生成
# 主色 #00A0C0 (青蓝), 描边 3.5px, viewBox 0 0 32 32
# 输出: website/assets/logo-16.png, logo-32.png, logo-180.png, logo-512.png, favicon.svg
Add-Type -AssemblyName System.Drawing

$BRAND = [System.Drawing.Color]::FromArgb(255, 0, 160, 192)

function Draw-V($size) {
    $ss = 4
    $S = $size * $ss
    $bmp = New-Object System.Drawing.Bitmap($S, $S)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.InterpolationMode = = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $scale = $S / 32.0
    $w = [single](3.5 * $scale)
    $pen = New-Object System.Drawing.Pen($BRAND, $w)
    $pen.StartCap = = [System.Drawing.Drawing2D.LineCap]::Round
    $pen.EndCap = = [System.Drawing.Drawing2D.LineCap]::Round
    $pen.LineJoin = = [System.Drawing.Drawing2D.LineJoin]::Round
    $pts = @(
        (New-Object System.Drawing.PointF([single](4*$scale), [single](8*$scale))),
        (New-Object System.Drawing.PointF([single](16*$scale), [single](28*$scale))),
        (New-Object System.Drawing.PointF([single](28*$scale), [single](8*$scale)))
    )
    $g.DrawLines($pen, $pts)
    $out = New-Object System.Drawing.Bitmap($size, $size)
    $gOut = [System.Drawing.Graphics]::FromImage($out)
    $gOut.InterpolationMode = = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $gOut.DrawImage($bmp, 0, 0, $size, $size)
    $g.Dispose(); $bmp.Dispose(); $gOut.Dispose()
    return $out
}

$dir = $PSScriptRoot
New-Item -ItemType Directory -Force -Path (Join-Path $dir 'assets') | Out-Null

# PNG 多尺寸
foreach ($s in 16, 32, 64, 128, 180, 512) {
    $img = Draw-V $s
    $path = Join-Path $dir "assets/logo-$s.png"
    $img.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    Write-Host "saved: $path"
}

# favicon.ico (含 16/32/48)
$imgs = @()
foreach ($s in 16, 32, 48) { $imgs += Draw-V $s }
$icoPath = Join-Path $dir 'favicon.ico'
# 用最大那张做容器,其它 append
$max = $imgs[-1]
$ms = New-Object System.IO.MemoryStream
$max.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
$bytes = $ms.ToArray()
# 用 System.Drawing.Imaging.IconLib 不够,改用 png 多尺寸但浏览器不支持;这里简单生成 32x32 ICO
$ico32 = Draw-V 32
$ico32.Save($icoPath, [System.Drawing.Imaging.ImageFormat]::Icon)
Write-Host "saved: $icoPath"