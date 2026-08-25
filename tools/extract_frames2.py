import av
import os
src = r"C:\Users\Administrator\Downloads\分享一个超好用桌面端微信 #AI #自动回复 #工具_最高画质.mp4"
out_dir = r"D:\minimax_backup\workspace\WechatAIBot-Rust\tools\frames2"
os.makedirs(out_dir, exist_ok=True)
container = av.open(src)
stream = container.streams.video[0]
saved = 0
last_t = -10
for frame in container.decode(stream):
    t = float(frame.pts * stream.time_base) if frame.pts is not None else 0
    if t < 60: continue
    if saved >= 50: break
    if t - last_t >= 8:
        img = frame.to_image()
        path = os.path.join(out_dir, f"frame_{saved:03d}_t{int(t)}s.png")
        img.save(path)
        print(f"saved {path}")
        saved += 1
        last_t = t
print(f"done saved {saved}")
