"""Write a Y4M clip of moving tag36h11 tags for Chrome's fake camera
(--use-file-for-fake-video-capture). Prints the ground-truth ids.
usage: python fake_camera.py out.y4m [frames]"""
import sys
import numpy as np
import bench  # same scene generator as the benchmark

out = sys.argv[1]; n = int(sys.argv[2]) if len(sys.argv) > 2 else 30
bench.rng = np.random.default_rng(11)
ids = [3, 42, 117]
with open(out, "wb") as f:
    f.write(f"YUV4MPEG2 W{bench.W} H{bench.H} F30:1 Ip A1:1 C420jpeg\n".encode())
    base = bench.background()
    for k in range(n):
        bg = base.copy()
        for j, tid in enumerate(ids):  # sizes 90, 55, 32 px; a fresh pose each frame
            bench.place(bg, tid, [90, 55, 32][j], 0.2)
        g = bench.degrade(bg, ["clean", "motion", "jpeg"][k % 3])
        f.write(b"FRAME\n"); f.write(g.tobytes()); f.write(bytes([128]) * (2 * (bench.W // 2) * (bench.H // 2)))
print("ids", ids, "frames", n)
