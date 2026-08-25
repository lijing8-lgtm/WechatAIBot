# 生成 V 字 LOGO ICO (对齐前端 icons.svelte logo: M4 8 L16 28 L28 8, #00A0C0, stroke 3.5, round)
# 多尺寸: 16/32/48/64/128/256
from PIL import Image, ImageDraw
import math

BRAND = (0, 160, 192, 255)  # #00A0C0

def draw_v(size):
    """按前端 SVG viewBox 0 0 32 32 等比缩放画 V 字"""
    # 高分辨率抗锯齿: 4x 超采样
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    scale = S / 32.0
    # SVG 坐标 (4,8)→(16,28)→(28,8), stroke-width 3.5 → 像素
    pts = [(4 * scale, 8 * scale), (16 * scale, 28 * scale), (28 * scale, 8 * scale)]
    w = 3.5 * scale
    # round cap/join: 用 line + 每端画圆
    d.line(pts, fill=BRAND, width=int(round(w)))
    r = w / 2
    for (x, y) in pts:
        d.ellipse([x - r, y - r, x + r, y + r], fill=BRAND)
    return img.resize((size, size), Image.LANCZOS)

sizes = [16, 32, 48, 64, 128, 256]
imgs = [draw_v(s) for s in sizes]
out = r"D:\minimax_backup\workspace\WechatAIBot-Rust\src-tauri\icons\icon.ico"
imgs[-1].save(out, format="ICO", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
print("saved:", out)

# 顺便存一张 256 PNG 预览
prev = r"D:\minimax_backup\workspace\WechatAIBot-Rust\tools\v_logo_ico_preview.png"
imgs[-1].save(prev)
print("preview:", prev)
