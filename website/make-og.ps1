# 生成 1200x630 OG 分享图 (微客AI助手)
Add-Type -AssemblyName System.Drawing
$W = 1200; $H = 630
$bmp = New-Object System.Drawing.Bitmap($W, $H)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = 'AntiAlias'
$g.TextRenderingHint = 'AntiAliasGridFit'
$g.InterpolationMode = 'HighQualityBicubic'

# 对角渐变背景 (与站点一致: #0a3d62 -> #1e6091 -> #16a085)
$rect = New-Object System.Drawing.Rectangle(0, 0, $W, $H)
$brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
    $rect,
    [System.Drawing.Color]::FromArgb(255, 10, 61, 98),
    [System.Drawing.Color]::FromArgb(255, 22, 160, 133),
    [System.Drawing.Drawing2D.LinearGradientMode]::ForwardDiagonal)
$g.FillRectangle($brush, $rect)

# 半透明装饰圆
$cyan = [System.Drawing.Color]::FromArgb(28, 255, 255, 255)
$cyanBrush = New-Object System.Drawing.SolidBrush($cyan)
$g.FillEllipse($cyanBrush, 880, -160, 520, 520)
$g.FillEllipse($cyanBrush, -140, 420, 420, 420)

function New-Font($name, $size, $bold) {
    $style = if ($bold) { [System.Drawing.FontStyle]::Bold } else { [System.Drawing.FontStyle]::Regular }
    return New-Object System.Drawing.Font($name, $size, $style)
}
$yahei = 'Microsoft YaHei'
$white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
$amber = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 255, 209, 102))

function Draw-Text($g, $text, $font, $brush, $x, $y) {
    $sf = New-Object System.Drawing.StringFormat
    $g.DrawString($text, $font, $brush, [single]$x, [single]$y, $sf)
}

# 顶部小标签
$fTag = New-Font $yahei 17 $false
$g.DrawString('个人微信 AI 客服 · Windows 桌面工具', $fTag, (New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(230,255,255,255))), 90.0, 96.0)

# 主标题
$fTitle = New-Font $yahei 88 $true
Draw-Text $g '微客AI助手' $fTitle $white 90 128

# 副标题
$fSub = New-Font $yahei 44 $true
Draw-Text $g '微信 AI 自动回复软件' $fSub $amber 90 282

# 卖点行
$fFeat = New-Font $yahei 26 $false
Draw-Text $g '7×24 秒回 · 知识库报价 · 客户感知不到机器人' $fFeat $white 90 390

# 右下"免费试用"胶囊按钮
$fBtn = New-Font $yahei 28 $true
$btnSize = $g.MeasureString('免费试用 7 天', $fBtn)
$btnW = [int]($btnSize.Width + 90); $btnH = 78
$btnX = 90; $btnY = 452
$path = New-Object System.Drawing.Drawing2D.GraphicsPath
$path.AddArc($btnX, $btnY, $btnH, $btnH, 90, 180) | Out-Null
$path.AddArc($btnX + $btnW - $btnH, $btnY, $btnH, $btnH, 270, 180) | Out-Null
$path.CloseFigure()
$whiteBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
$g.FillPath($whiteBrush, $path)
$darkBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 10, 61, 98))
$g.DrawString('免费试用 7 天', $fBtn, $darkBrush, ($btnX + 45).ToString(), ($btnY + 18).ToString())

# 右下角域名
$fUrl = New-Font $yahei 22 $false
$g.DrawString('dingdang.asia/microai', $fUrl, (New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(200,255,255,255))), ($W - 420).ToString(), ($H - 70).ToString())

$out = Join-Path $PSScriptRoot 'og-image.png'
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Host "saved: $out"
(Get-Item $out).Length
