import av
import os
import sys

src = r"C:\Users\Administrator\Downloads\分享一个超好用桌面端微信 #AI #自动回复 #工具_最高画质.mp4"
out_dir = r"D:\minimax_backup\workspace\WechatAIBot-Rust\tools\frames"
os.makedirs(out_dir, exist_ok=True)

container = av.open(src)
stream = container.streams.video[0]
stream.thread_type = "AUTO"
duration_sec = float(container.duration / av.time_base) if container.duration else None
print(f"duration: {duration_sec}s, fps: {float(stream.average_rate)}, size: {stream.codec_context.width}x{stream.codec_context.height}")

# 每 2 秒抽 1 帧, 但最多 30 帧
target_n = 30
interval_sec = 2 if (duration_sec and duration_sec > 60) else max(1.0, (duration_sec or 30) / target_n)
print(f"interval: {interval_sec}s")

frame_count = 0
saved = 0
last_save_t = -interval_sec

for frame in container.decode(stream):
    t = float(frame.pts * stream.time_base) if frame.pts is not None else float(frame_count / float(stream.average_rate))
    if t - last_save_t >= interval_sec and saved < target_n:
        img = frame.to_image()
        path = f"{out_dir}\\frame_{saved:03d}_t{int(t)}s.png"
        img.save(path)
        print(f"saved {path}")
        saved += 1
        last_save_t = t
    frame_count += 1

print(f"done, saved {saved} frames from {frame_count} total")
