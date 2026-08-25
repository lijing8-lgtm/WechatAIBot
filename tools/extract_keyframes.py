import av
import os
import numpy as np
from PIL import Image

src = r"C:\Users\Administrator\Downloads\分享一个超好用桌面端微信 #AI #自动回复 #工具_最高画质.mp4"
out_dir = r"D:\minimax_backup\workspace\WechatAIBot-Rust\tools\keyframes"
os.makedirs(out_dir, exist_ok=True)

container = av.open(src)
stream = container.streams.video[0]
duration = float(container.duration / av.time_base)
print(f"duration: {duration:.1f}s, fps: {float(stream.average_rate)}")

# 每秒抽 1 帧 (495 帧), 然后用 frame diff 检测变化大的关键帧
saved = 0
last_frame = None
last_save_t = -10
keyframes = []

frames = []
for frame in container.decode(stream):
    t = float(frame.pts * stream.time_base) if frame.pts is not None else 0
    img = frame.to_image()
    arr = np.array(img.convert("L").resize((128, 72)))  # 灰度缩到 128x72
    frames.append((t, img, arr))

print(f"decoded {len(frames)} frames")

# 计算相邻帧差 (取变化大的时刻)
diffs = []
for i in range(1, len(frames)):
    diff = np.abs(frames[i][2].astype(int) - frames[i-1][2].astype(int)).mean()
    diffs.append((frames[i][0], diff))

# 阈值: 平均变化 > 8 算场景切换
threshold = np.percentile([d[1] for d in diffs], 90)
print(f"diff threshold (p90): {threshold:.2f}")

# 输出关键帧 (场景切换 OR 每 6s 一次)
saved = 0
for t, img, arr in frames:
    is_scene_change = False
    if t > 0:
        idx = next((i for i, (tt, _) in enumerate(diffs) if abs(tt - t) < 0.5), None)
        if idx is not None and diffs[idx][1] > threshold:
            is_scene_change = True
    is_regular = (t - last_save_t >= 6.0)

    if is_scene_change or is_regular:
        path = os.path.join(out_dir, f"kf_{saved:03d}_t{t:06.1f}s.png")
        img.save(path)
        flag = "SCENE" if is_scene_change else "REG"
        print(f"saved [{flag}] {path}")
        saved += 1
        last_save_t = t

print(f"\ndone, saved {saved} keyframes")
