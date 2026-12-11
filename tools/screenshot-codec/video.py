#!/usr/bin/env python3
"""Stitch the full-screen frames into videos, oldest first, one stream per screen size.

  python video.py MANIFEST.tsv SRC_DIR OUTDIR --size 3456x2234 --enc x264-crf23,x265-crf24 [--keep DIR]

Each PNG is decoded once and the raw RGB goes to every encoder's stdin at
the same time. Writes OUTDIR/<size>.<enc>.mp4 and one JSON line per encoder
on stdout: frames, bytes, wall seconds. With --keep it then extracts the
quality-sample frames (the same seeded 24 as codecs.py) back to PNG.
SRC_DIR is only read.
"""
import argparse, json, os, random, subprocess, sys, time
import numpy as np
from PIL import Image

ENC = {
    "x264-crf23":    "-c:v libx264 -preset medium -crf 23 -pix_fmt yuv420p",
    "x264-crf18-444": "-c:v libx264 -preset medium -crf 18 -pix_fmt yuv444p",
    "x265-crf24":    "-c:v libx265 -preset medium -crf 24 -pix_fmt yuv420p -tag:v hvc1 -x265-params log-level=error",
    "x265-crf28-444": "-c:v libx265 -preset medium -crf 28 -pix_fmt yuv444p -tag:v hvc1 -x265-params log-level=error",
    "hevc-vt-q55":   "-c:v hevc_videotoolbox -q:v 55 -pix_fmt yuv420p -tag:v hvc1",
    # libsvtav1 in this ffmpeg build refuses CRF mode (it always passes a target bitrate), so AV1 is libaom.
    "av1-aom-crf35": "-c:v libaom-av1 -usage realtime -cpu-used 8 -crf 35 -b:v 0 -row-mt 1 -tiles 4x2 -pix_fmt yuv420p",
}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("manifest"); ap.add_argument("src"); ap.add_argument("outdir")
    ap.add_argument("--size", required=True); ap.add_argument("--enc", required=True)
    ap.add_argument("--keep", default="")
    a = ap.parse_args()
    W, H = map(int, a.size.split("x"))
    frames = []
    for i, l in enumerate(open(a.manifest)):
        taken, b, w, h, name = l.rstrip("\n").split("\t")
        frames.append({"idx": i, "bytes": int(b), "w": int(w), "h": int(h), "name": name})
    keep = set(f["idx"] for f in random.Random(20261204).sample(frames, 24))
    sel = [f for f in frames if f["w"] == W and f["h"] == H]
    os.makedirs(a.outdir, exist_ok=True)
    procs = {}
    for e in a.enc.split(","):
        out = os.path.join(a.outdir, f"{a.size}.{e}.mp4")
        cmd = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24",
               "-s", a.size, "-r", "1", "-i", "-", *ENC[e].split(), "-g", "600", out]
        procs[e] = (subprocess.Popen(cmd, stdin=subprocess.PIPE), out)
    t0 = time.time()
    for n, f in enumerate(sel):
        raw = np.ascontiguousarray(np.asarray(Image.open(os.path.join(a.src, f["name"])).convert("RGB"))).tobytes()
        for p, _ in procs.values(): p.stdin.write(raw)
        if n % 100 == 0: print(f"{n}/{len(sel)} {time.time() - t0:.0f}s", file=sys.stderr, flush=True)
    for e, (p, out) in procs.items():
        p.stdin.close(); p.wait()
    wall = time.time() - t0
    orig = sum(f["bytes"] for f in sel)
    for e, (p, out) in procs.items():
        print(json.dumps({"size": a.size, "enc": e, "frames": len(sel), "orig": orig, "bytes": os.path.getsize(out),
                          "wall_s_shared": round(wall, 1), "rc": p.returncode}), flush=True)
        if a.keep:
            for pos, f in enumerate(sel):
                if f["idx"] in keep:
                    dst = os.path.join(a.keep, f"{f['idx']:04d}.{e}.png")
                    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", out,
                                    "-vf", f"select=eq(n\\,{pos})", "-frames:v", "1", dst], check=True)

if __name__ == "__main__":
    main()
