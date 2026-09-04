# -*- coding: utf-8 -*-
# gen_icon.py - 微客AI助手 logo generator (boss 9/1 21:45 approved)
# Style ref: 微泡回复助手 (blue AI bubble + reply loop arrows), original artwork
from PIL import Image, ImageDraw, ImageFont, ImageOps
import os, math

SS = 2048          # supersample canvas
OUT = 1024         # master output
R = os.path.dirname(os.path.abspath(__file__))
ICON_DIR = os.path.abspath(os.path.join(R, '..', 'icons'))

C_TOP = (66, 165, 245)    # #42A5F5
C_BOT = (21, 101, 192)    # #1565C0
WHITE = (255, 255, 255, 255)
C_AI = (21, 101, 192, 255)

def rounded_mask(size, radius):
    m = Image.new('L', size, 0)
    d = ImageDraw.Draw(m)
    d.rounded_rectangle([0, 0, size[0]-1, size[1]-1], radius=radius, fill=255)
    return m

def build():
    img = Image.new('RGBA', (SS, SS), (0, 0, 0, 0))

    # 1. diagonal gradient bg
    grad = Image.new('RGBA', (SS, SS))
    gp = grad.load()
    for y in range(SS):
        for step in range(0, SS, 4):   # coarse horizontal gradient (diagonal feel via row loop)
            pass
    # faster: build 1px-wide vertical gradient column then paste rotated diagonal approximation
    grad = Image.new('RGBA', (SS, SS))
    top_col = Image.new('RGBA', (SS, SS), C_TOP + (255,))
    bot_col = Image.new('RGBA', (SS, SS), C_BOT + (255,))
    mask = Image.new('L', (SS, SS))
    mp = mask.load()
    for y in range(SS):
        v = int(255 * y / SS)
        for x in range(0, SS):
            pass
    # use numpy-free gradient: per-row alpha
    for y in range(SS):
        ImageDraw.Draw(mask).line([(0, y), (SS, y)], fill=int(255 * y / SS))
    grad = Image.composite(bot_col, top_col, mask)
    bg_mask = rounded_mask((SS, SS), 430)
    img.paste(grad, (0, 0), bg_mask)

    d = ImageDraw.Draw(img)

    # 2. circular reply-loop arrows (two arcs, clockwise)
    cx, cy, r = SS//2, SS//2, 760
    w = 90
    box = [cx-r, cy-r, cx+r, cy+r]
    # arc angles (degrees, PIL 0=3 o'clock, clockwise positive)
    d.arc(box, start=115, end=170, fill=WHITE, width=w)
    d.arc(box, start=295, end=350, fill=WHITE, width=w)
    # arrowheads (triangles at arc ends, tangent direction = clockwise)
    def arrow(angle_deg, tip_forward=True):
        a = math.radians(angle_deg)
        px, py = cx + r*math.cos(a), cy + r*math.sin(a)
        # tangent (clockwise direction) = (-sin, cos)
        tx, ty = -math.sin(a), math.cos(a)
        L, W = 150, 130
        tipx, tipy = px + tx*L, py + ty*L
        nx, ny = -ty, tx
        p1 = (tipx, tipy)
        p2 = (px - nx*W/2, py - ny*W/2)
        p3 = (px + nx*W/2, py + ny*W/2)
        d.polygon([p1, p2, p3], fill=WHITE)
    arrow(172)   # at end of first arc (moving clockwise)
    arrow(352)

    # 3. white chat bubble (rounded rect + tail)
    bx1, by1, bx2, by2 = 472, 620, 1576, 1330
    d.rounded_rectangle([bx1, by1, bx2, by2], radius=150, fill=WHITE)
    d.polygon([(640, 1300), (560, 1560), (880, 1320)], fill=WHITE)

    # 4. "AI" text
    font = ImageFont.truetype(r'C:\Windows\Fonts\arialbd.ttf', 480)
    bbox = d.textbbox((0, 0), "AI", font=font)
    tw, th = bbox[2]-bbox[0], bbox[3]-bbox[1]
    tx = (bx1+bx2)/2 - tw/2 - bbox[0]
    ty = (by1+by2)/2 - th/2 - bbox[1] - 10
    d.text((tx, ty), "AI", font=font, fill=C_AI)

    # downscale to master
    return img.resize((OUT, OUT), Image.LANCZOS)

master = build()
os.makedirs(ICON_DIR, exist_ok=True)
master.save(os.path.join(ICON_DIR, 'icon.png'))
master.resize((256, 256), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128@2x.png'))
master.resize((128, 128), Image.LANCZOS).save(os.path.join(ICON_DIR, '128x128.png'))
master.resize((32, 32), Image.LANCZOS).save(os.path.join(ICON_DIR, '32x32.png'))
# ico: manual multi-size PNG container (Pillow save(sizes=) bug produced single 16x16 entry)
import io as _io, struct as _struct
_sizes = [(256,256),(64,64),(48,48),(32,32),(24,24),(16,16)]
_blobs = []
for _s in _sizes:
    _im = master.resize(_s, Image.LANCZOS)
    _b = _io.BytesIO(); _im.save(_b, 'PNG'); _blobs.append((_s, _b.getvalue()))
_hdr = _struct.pack('<HHH', 0, 1, len(_blobs))
_off = 6 + 16*len(_blobs)
_ent = b''; _dat = b''
for (_w,_h), _blob in _blobs:
    _ent += _struct.pack('<BBBBHHII', _w%256, _h%256, 0, 0, 1, 32, len(_blob), _off)
    _dat += _blob; _off += len(_blob)
open(os.path.join(ICON_DIR, 'icon.ico'),'wb').write(_hdr + _ent + _dat)
# icns (mac, unused on win but keep bundle happy)
try:
    master.save(os.path.join(ICON_DIR, 'icon.icns'))
except Exception as e:
    print('icns skip:', e)
# preview copy for boss review
master.resize((512, 512), Image.LANCZOS).save(os.path.join(R, 'icon_preview_512.png'))
print('OK icons written to', ICON_DIR)
