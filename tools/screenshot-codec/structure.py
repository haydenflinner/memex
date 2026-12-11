#!/usr/bin/env python3
"""The structure codec: a screen as text + layout + a tiny picture, not pixels.

  python structure.py MANIFEST.tsv SRC_DIR OCR.jsonl OUT.json [--recon DIR]

Streams per frame, each measured alone (xz per frame) and across the corpus
(one xz stream, so text repeated between frames, such as menus, the clock
and window chrome, costs almost nothing the second time):
  text    OCR lines, newline separated
  layout  each line as "x y w h text" with the box in macOS points on a 4 pt grid
  gist    a WebP thumbnail of the whole screen (q40) at 32, 64 and 128 px wide
With --recon it renders a reconstruction for the quality-sample frames (the
same seeded 24 as codecs.py): the 64 px gist upscaled, with each OCR line
drawn into its box. That is a crude stand-in for a generative decoder.
SRC_DIR is only read.
"""
import argparse, io, json, lzma, os, random
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter

FONT = "/System/Library/Fonts/SFNS.ttf"

def xz(b): return len(lzma.compress(b, preset=9 | lzma.PRESET_EXTREME))

def layout_text(rec, scale):
    out = []
    for l in rec["lines"]:
        x, y, w, h = (int(round(v / scale / 4)) for v in l["b"])  # pixels -> points -> 4 pt grid
        out.append(f"{x} {y} {w} {h} {l['t']}")
    return "\n".join(out)

def gist(im, width):
    h = max(1, round(im.height * width / im.width))
    b = io.BytesIO()
    im.resize((width, h), Image.LANCZOS).save(b, "WEBP", quality=40, method=6)
    return b.getvalue()

def recon(im_size, rec, g64):
    W, H = im_size
    base = Image.open(io.BytesIO(g64)).convert("RGB").resize((W, H), Image.BICUBIC).filter(ImageFilter.GaussianBlur(4))
    d = ImageDraw.Draw(base)
    arr = np.asarray(base)
    for l in rec["lines"]:
        x, y, w, h = l["b"]
        if w <= 0 or h <= 0: continue
        bg = arr[min(H - 1, y + h // 2), min(W - 1, x + w // 2)].astype(int)
        d.rectangle([x, y, x + w, y + h], fill=tuple(bg))
        fg = (0, 0, 0) if bg.sum() > 384 else (255, 255, 255)
        size = max(6, int(h * 0.8))
        f = ImageFont.truetype(FONT, size)
        tw = d.textlength(l["t"], font=f)
        if tw > w * 1.05:  # fit the line into its box
            f = ImageFont.truetype(FONT, max(6, int(size * w / tw)))
        d.text((x, y + h * 0.05), l["t"], font=f, fill=fg)
    return base

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("manifest"); ap.add_argument("src"); ap.add_argument("ocr"); ap.add_argument("out")
    ap.add_argument("--recon", default="")
    a = ap.parse_args()
    frames = [l.rstrip("\n").split("\t") for l in open(a.manifest)]
    ocr = {}
    for l in open(a.ocr):
        r = json.loads(l); ocr[os.path.basename(r["path"])] = r
    keep = set(i for i, _ in random.Random(20261204).sample(list(enumerate(frames)), 24))
    per = {k: 0 for k in ("text", "layout", "gist32", "gist64", "gist128")}
    raw = {"text": 0, "layout": 0}
    corpus = {"text": [], "layout": []}
    n = 0; nlines = 0; nchars = 0; rows = []
    if a.recon: os.makedirs(a.recon, exist_ok=True)
    for i, (taken, b, w, h, name) in enumerate(frames):
        rec = ocr.get(name)
        if rec is None or "lines" not in rec: continue
        n += 1
        scale = 2 if int(w) >= 2000 else 1  # Retina frames are 2 px per point
        t = "\n".join(l["t"] for l in rec["lines"]).encode()
        lay = layout_text(rec, scale).encode()
        im = Image.open(os.path.join(a.src, name)).convert("RGB")
        g = {k: gist(im, k) for k in (32, 64, 128)}
        row = {"idx": i, "lines": len(rec["lines"]), "chars": len(t), "text_xz": xz(t), "layout_xz": xz(lay),
               "gist32": len(g[32]), "gist64": len(g[64]), "gist128": len(g[128])}
        rows.append(row)
        per["text"] += row["text_xz"]; per["layout"] += row["layout_xz"]
        for k in (32, 64, 128): per[f"gist{k}"] += len(g[k])
        raw["text"] += len(t); raw["layout"] += len(lay)
        corpus["text"].append(t); corpus["layout"].append(lay)
        nlines += len(rec["lines"]); nchars += len(t)
        if a.recon and i in keep:
            recon(im.size, rec, g[64]).save(os.path.join(a.recon, f"{i:04d}.structure.png"))
    res = {"frames": n, "lines_per_frame": round(nlines / n, 1), "chars_per_frame": round(nchars / n, 1),
           "raw_per_frame": {k: round(v / n) for k, v in raw.items()},
           "xz_each_frame_per_frame": {k: round(v / n) for k, v in per.items()},
           "xz_whole_corpus_per_frame": {k: round(xz(b"\n\x00\n".join(v)) / n) for k, v in corpus.items()}}
    json.dump({"summary": res, "frames": rows}, open(a.out, "w"))
    print(json.dumps(res, indent=1))

if __name__ == "__main__":
    main()
