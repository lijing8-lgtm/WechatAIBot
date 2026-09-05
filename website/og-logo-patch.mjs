import fs from 'fs';
let t = fs.readFileSync('D:/minimax_backup/workspace/WechatAIBot-Rust/website/make-og.ps1', 'utf8');
const wm = '# 大 V logo 水印 (右下半透明)';
const i = t.indexOf(wm);
const end = t.indexOf('function New-Font');
if (i > 0 && end > i) {
  const repl = [
    '# 真 logo (绿底白V气泡) 左上角',
    "$logo = [System.Drawing.Image]::FromFile((Join-Path $PSScriptRoot 'assets\\logo-512.png'))",
    '$g.DrawImage($logo, 70, 66, 150, 150)',
    '$logo.Dispose()',
    '',
    '',
  ].join('\n');
  t = t.slice(0, i) + repl + t.slice(end);
  fs.writeFileSync('D:/minimax_backup/workspace/WechatAIBot-Rust/website/make-og.ps1', t);
  console.log('og script: watermark -> real logo OK');
} else {
  console.log('PATTERN MISS i=' + i + ' end=' + end);
  process.exit(1);
}