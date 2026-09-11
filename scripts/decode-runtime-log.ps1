# Decode GBK-encoded runtime.log to UTF-8 for readable analysis
$src = "C:\Users\Administrator\AppData\Local\WechatAIBot-Rust\data\runtime.log"
$dst = "D:\minimax_backup\workspace\WechatAIBot-Rust\tests\last-run\runtime-decoded.txt"
[System.IO.File]::WriteAllText($dst, [System.IO.File]::ReadAllBytes($src), [System.Text.Encoding]::GetEncoding('GB18030'))
Write-Host "OK -> $dst"