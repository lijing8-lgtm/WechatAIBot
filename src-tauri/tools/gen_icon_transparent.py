# -*- coding: utf-8 -*-
# A9-3 (老板 9/2 13:07 反馈 "任务栏图标有难看白边"): 把圆角矩形四角的外接白底抠成透明
#   根因: gen_icon_from_source.py 裁成方图后, 圆角 logo 四角仍是白色 RGB(~252),
#         任务栏浅色底上白色不透明 → 一圈白边。修: 从图像边界 flood-fill 白色连通域 → alpha=0
#   只抠"与边界连通的白", 保留 V 字白色与气泡内部白色 (被绿色封闭, 不连边界)
from PIL import Image, ImageFilter
import numpy as np
import os, io, struct
from collections import deque

R = os.path.dirname(os.path.abspath(__file__))
ICON_DIR = os.path.abspath(os.path.join(R, '..', 'icons'))
master = Image.open(os.path.join(ICON_DIR, 'icon.png')).convert('RGB')
a = np.asarray(master).astype(int)
H, W = a.shape[:2]

# 近白 (灰白) 掩码
white = (a.min(axis=2) > 215) & ((a.max(axis=2) - a.min(axis=2)) < 40)

# BFS 从边界白色种子 flood-fill (4 邻域)
reach = np.zeros((H, W), dtype=bool)
dq = deque()
for x in range(W):
    for y in (0, H - 1):
        if white[y, x] and not reach[y, x]:
            reach[y, x] = True; dq.append((y, x))
for y in range(H):
    for x in (0, W - 1):
        if white[y, x] and not reach[y, x]:
            reach[y, x] = True; dq.append((y, x))
while dq:
    y, x = dq.popleft()
    for ny, nx in ((y-1,x),(y+1,x),(y,x-1),(y,x+1)):
        if 0 <= ny < H and 0 <= nx < W and white[ny, nx] and not reach[ny, nx]:
            reach[ny, nx] = True; dq.append((ny, nx))

print('boundary-white(flood) pct:', round(reach.mean()*100, 2), '%')

# alpha: 外接白=0, 其余=255; 边缘用白度羽化消除锯齿
alpha = np.where(reach, 0, 255).astype(np.uint8)
rgba = np.dstack([np.asarray(master), alpha])
img = Image.fromarray(rgba, 'RGBA')

# 羽化: 对 alpha 通道做一次 1px 高斯, 让圆角边缘平滑
al = img.split()[3].filter(ImageFilter.GaussianBlur(1.2))
img.putalpha(al)

img.save(os.path.join(ICON_DIR, 'icon.png'))
img.resize((256, 256), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128@2x.png'))
img.resize((128, 128), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128.png'))
img.resize((32, 32), Image.LANCZOS).save(os.path.join(ICON_DIR, '32x32.png'))

# ICO: 多尺寸 PNG 容器 (RGBA 透明), 首条目 256x256
_sizes = [(256, 256), (64, 64), (48, 48), (32, 32), (24, 24), (16, 16)]
_blobs = []
for _s in _sizes:
    _im = img.resize(_s, Image.LANCZOS)
    _b = io.BytesIO(); _im.save(_b, 'PNG'); _blobs.append((_s, _b.getvalue()))
_hdr = struct.pack('<HHH', 0, 1, len(_blobs))
_off = 6 + 16 * len(_blobs)
_ent = b''; _dat = b''
for (_w, _h), _blob in _blobs:
    _ent += struct.pack('<BBBBHHII', _w % 256, _h % 256, 0, 0, 1, 32, len(_blob), _off)
    _dat += _blob; _off += len(_blob)
open(os.path.join(ICON_DIR, 'icon.ico'), 'wb').write(_hdr + _ent + _dat)

img.resize((512, 512), Image.LANCZOS).save(os.path.join(R, 'icon_preview_512.png'))

# 验证四角透明
chk = np.asarray(Image.open(os.path.join(ICON_DIR, 'icon.png')).convert('RGBA'))
print('corner alpha TL/TR/BL/BR:', chk[0,0,3], chk[0,-1,3], chk[-1,0,3], chk[-1,-1,3])
print('center RGBA:', chk[512,512])
print('OK: icons regenerated with transparent corners')
