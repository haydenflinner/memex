#!/usr/bin/env python3
"""Snapshot the screenshot corpus: one TSV row per file, oldest first.

  python manifest.py ~/Desktop > manifest.tsv

Read-only: it opens each PNG only to read its header. Columns: taken (ISO
time from the file name, else mtime), bytes, width, height, name.
"""
import os, re, sys, datetime
from PIL import Image

PAT = re.compile(r"^(Screenshot 202|Screen Shot).*\.png$")
TS = re.compile(r"(\d{4}-\d{2}-\d{2}) at (\d{1,2})\.(\d{2})\.(\d{2})\s*([AP]M)")

def taken(name, path):
    m = TS.search(name.replace(" ", " "))
    if m:
        d, h, mi, s, ap = m.groups()
        h = int(h) % 12 + (12 if ap == "PM" else 0)
        return f"{d}T{h:02d}:{mi}:{s}"
    return datetime.datetime.fromtimestamp(os.stat(path).st_mtime).strftime("%Y-%m-%dT%H:%M:%S")

root = os.path.expanduser(sys.argv[1])
rows = []
for name in os.listdir(root):
    if not PAT.match(name):
        continue
    p = os.path.join(root, name)
    with Image.open(p) as im:
        w, h = im.size
    rows.append((taken(name, p), os.path.getsize(p), w, h, name))
rows.sort()
for r in rows:
    print("\t".join(map(str, r)))
