# -*- coding: utf-8 -*-
# gen_icon_from_source.py - 老板 9/1 23:08 拍板: 用即梦绿底 V+气泡 logo 替换全部图标
# 去白边: 检测绿色主体 bbox 裁切 (右下角即梦水印在白色区, 裁掉即消失)
from PIL import Image
import numpy as np
import os, io, struct

R = os.path.dirname(os.path.abspath(__file__))
ICON_DIR = os.path.abspath(os.path.join(R, '..', 'icons'))
SRC = os.path.join(R, 'logo_source.jpg')

im = Image.open(SRC).convert('RGB')
a = np.asarray(im).astype(int)
# 绿色主体: G 明显高且非白 (白: 三通道都>240)
green = (a[:,:,1] > 120) & (a[:,:,1] - a[:,:,0] > 30) & (a[:,:,1] - a[:,:,2] > 30)
ys, xs = np.where(green)
y0, y1, x0, x1 = ys.min(), ys.max(), xs.min(), xs.max()
print('green bbox:', x0, y0, x1, y1, 'size', x1-x0, y1-y0)

# 裁切为正方形 (取中心, 边长=最大边)
w, h = x1-x0+1, y1-y0+1
side = max(w, h)
cx, cy = (x0+x1)//2, (y0+y1)//2
half = side//2
box = (cx-half, cy-half, cx+half, cy+half)
crop = im.crop(box)
print('cropped to', crop.size)

master = crop.resize((1024, 1024), Image.LANCZOS)
os.makedirs(ICON_DIR, exist_ok=True)
master.save(os.path.join(ICON_DIR, 'icon.png'))
master.resize((256, 256), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128@2x.png'))
master.resize((128, 128), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128.png'))
master.resize((32, 32), Image.LANCZOS).save(os.path.join(ICON_DIR, '32x32.png'))

# ico: 手动多尺寸 PNG 容器, 首条目必须 256x256 (tauri-build 只嵌第一个条目)
_sizes = [(256,256),(64,64),(48,48),(32,32),(24,24),(16,16)]
_blobs = []
for _s in _sizes:
    _im = master.resize(_s, Image.LANCZOS)
    _b = io.BytesIO(); _im.save(_b, 'PNG'); _blobs.append((_s, _b.getvalue()))
_hdr = struct.pack('<HHH', 0, 1, len(_blobs))
_off = 6 + 16*len(_blobs)
_ent = b''; _dat = b''
for (_w,_h), _blob in _blobs:
    _ent += struct.pack('<BBBBHHII', _w%256, _h%256, 0, 0, 1, 32, len(_blob), _off)
    _dat += _blob; _off += len(_blob)
open(os.path.join(ICON_DIR, 'icon.ico'),'wb').write(_hdr + _ent + _dat)

# icns
try:
    master.save(os.path.join(ICON_DIR, 'icon.icns'))
except Exception as e:
    print('icns skip:', e)

# 前端资产: 256px 方图给 App.svelte 用
front = os.path.abspath(os.path.join(R, '..', '..', 'src', 'assets'))
os.makedirs(front, exist_ok=True)
master.resize((256, 256), Image.LANCZOS).save(os.path.join(front, 'logo.png'))

# 预览
master.resize((512, 512), Image.LANCZOS).save(os.path.join(R, 'icon_preview_512.png'))
print('OK: icons + frontend logo.png written')
