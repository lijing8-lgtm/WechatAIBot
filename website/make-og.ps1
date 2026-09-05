# 重画 OG 图: 背景带 V logo 水印
Add-Type -AssemblyName System.Drawing
$W = 1200; $H = 630
$bmp = New-Object System.Drawing.Bitmap($W, $H)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.TextRenderingHint = 'AntiAliasGridFit'
$g.InterpolationMode = 'HighQualityBicubic'

$rect = New-Object System.Drawing.Rectangle(0, 0, $W, $H)
$brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
    $rect,
    [System.Drawing.Color]::FromArgb(255, 10, 37, 64),
    [System.Drawing.Color]::FromArgb(255, 22, 160, 133),
    [System.Drawing.Drawing2D.LinearGradientMode]::ForwardDiagonal)
$g.FillRectangle($brush, $rect)

# 半透明装饰
$cyan = [System.Drawing.Color]::FromArgb(28, 255, 255, 255)
$g.FillEllipse((New-Object System.Drawing.SolidBrush($cyan)), 880, -160, 520, 520)
$g.FillEllipse((New-Object System.Drawing.SolidBrush($cyan)), -140, 420, 420, 420)

# 大 V logo 水印 (右下半透明)
$VBRAND = [System.Drawing.Color]::FromArgb(40, 0, 160, 192)
$pen = New-Object System.Drawing.Pen($VBRAND, [single]42)
$pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
$scale = 9.0
$pts = @(
    (New-Object System.Drawing.PointF([single](4*$scale+780), [single](8*$scale+340))),
    (New-Object System.Drawing.PointF([single](16*$scale+780), [single](28*$scale+340))),
    (New-Object System.Drawing.PointF([single](28*$scale+780), [single](8*$scale+340)))
)
$g.DrawLines($pen, $pts)

function New-Font($name, $size, $bold) {
    $style = if ($bold) { 'Bold' } else { 'Regular' }
    return New-Object System.Drawing.Font($name, $size, [System.Drawing.FontStyle]$style)
}
$yahei = 'Microsoft YaHei'
$white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
$amber = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 255, 209, 102))

$g.DrawString('PC 桌面 AI 智能客服 · Windows 工具 · 7 天免费试用', (New-Font $yahei 17 $false), (New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(230,255,255,255))), 90.0, 96.0)

$fTitle = New-Font $yahei 88 $true
$g.DrawString('微客AI助手', $fTitle, $white, 90, 128)

$fSub = New-Font $yahei 44 $true
$g.DrawString('微信 AI 自动回复软件', $fSub, $amber, 90, 282)

$fFeat = New-Font $yahei 26 $false
$g.DrawString('7×24 秒回 · 知识库报价 · 客户感知不到机器人', $fFeat, $white, 90, 390)

# 免费试用按钮
$fBtn = New-Font $yahei 28 $true
$btnSize = $g.MeasureString('免费试用 7 天', $fBtn)
$btnW = [int]($btnSize.Width + 90); $btnH = 78
$btnX = 90; $btnY = 462
$path = New-Object System.Drawing.Drawing2D.GraphicsPath
$path.AddArc($btnX, $btnY, $btnH, $btnH, 90, 180) | Out-Null
$path.AddArc($btnX + $btnW - $btnH, $btnY, $btnH, $btnH, 270, 180) | Out-Null
$path.CloseFigure()
$g.FillPath((New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)), $path)
$darkBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 0, 160, 192))
$g.DrawString('免费试用 7 天', $fBtn, $darkBrush, ($btnX + 45).ToString(), ($btnY + 18).ToString())

# 右下域名
$fUrl = New-Font $yahei 22 $false
$g.DrawString('dingdang.asia/microai', $fUrl, (New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(200,255,255,255))), ($W - 420).ToString(), ($H - 70).ToString())

$out = Join-Path $PSScriptRoot 'og-image.png'
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Host "saved: $out"
(Get-Item $out).Length