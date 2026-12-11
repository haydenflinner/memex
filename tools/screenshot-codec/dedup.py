#!/usr/bin/env python3
"""Inter-frame redundancy in the screenshot corpus, and a lossless tile-dedup codec.

  python dedup.py MANIFEST.tsv SRC_DIR OUT.jsonl [--residual] [--jobs 3]

Frames are visited oldest first. Per frame it records:
  - exact: the pixels equal an earlier frame's pixels
  - dhash_prev / dhash_min: Hamming distance (64-bit dHash) to the previous
    frame and to the nearest earlier frame
  - new_t32/64/128: the fraction of tiles at that size whose exact pixels
    never appeared in any earlier frame (at any position)
  - flat64: the fraction of 64 px tiles that are one solid colour
With --residual it also encodes the frame with every already-seen 64 px tile
painted black (lossless JPEG XL, effort 7, the same settings as jxl-ll-e7),
plus a tile map (0 = literal, 1 = same tile as the previous frame at this
spot, else 2 + global tile id) packed as varints and xz-compressed. The
decoder needs only earlier frames, so the codec is lossless and causal.
SRC_DIR is only read.
"""
import argparse, hashlib, json, lzma, os, subprocess, sys, tempfile, threading, time
from concurrent.futures import ThreadPoolExecutor
import numpy as np
from PIL import Image

def dhash(img):
    g = np.asarray(img.convert("L").resize((9, 8), Image.BILINEAR), dtype=np.int16)
    bits = (g[:, 1:] > g[:, :-1]).flatten()
    return int("".join("1" if b else "0" for b in bits), 2)

def tiles(a, T):
    h, w, c = a.shape
    H, W = -(-h // T) * T, -(-w // T) * T
    p = np.zeros((H, W, c), a.dtype); p[:h, :w] = a
    return p.reshape(H // T, T, W // T, T, c).swapaxes(1, 2)  # (rows, cols, T, T, c)

_MULT = {}
def tile_hashes(t):
    """64-bit hash of each tile: a random linear form over its bytes, mod 2^64, then mixed."""
    R, C = t.shape[:2]
    words = np.ascontiguousarray(t).reshape(R * C, -1).view(np.uint64)
    n = words.shape[1]
    if n not in _MULT:
        _MULT[n] = np.random.default_rng(n).integers(1, 2**63, size=n, dtype=np.uint64) | np.uint64(1)
    with np.errstate(over="ignore"):
        h = (words * _MULT[n]).sum(axis=1, dtype=np.uint64)
        h ^= h >> np.uint64(31); h *= np.uint64(0x9E3779B97F4A7C15); h ^= h >> np.uint64(29)
    return h

class HashMap:
    """uint64 key -> int value, sorted numpy arrays plus a small pending buffer."""
    def __init__(self):
        self.k = np.empty(0, np.uint64); self.v = np.empty(0, np.int64)
        self.pk = {}
    def lookup(self, keys):  # value, or -1 if absent
        out = np.full(len(keys), -1, np.int64)
        if len(self.k):
            i = np.minimum(np.searchsorted(self.k, keys), len(self.k) - 1)
            hit = self.k[i] == keys
            out[hit] = self.v[i[hit]]
        for j in np.nonzero(out < 0)[0]:
            out[j] = self.pk.get(int(keys[j]), -1)
        return out
    def add(self, keys, vals):
        for k, v in zip(keys.tolist(), vals.tolist()): self.pk.setdefault(k, v)
        if len(self.pk) > 2_000_000: self.flush()
    def flush(self):
        if not self.pk: return
        k = np.fromiter(self.pk.keys(), np.uint64, len(self.pk)); v = np.fromiter(self.pk.values(), np.int64, len(self.pk))
        k = np.concatenate([self.k, k]); v = np.concatenate([self.v, v])
        o = np.argsort(k, kind="stable"); self.k, self.v = k[o], v[o]; self.pk = {}
    def __len__(self): return len(self.k) + len(self.pk)

def varints(xs):
    out = bytearray()
    for x in xs:
        while x >= 0x80: out.append((x & 0x7F) | 0x80); x >>= 7
        out.append(x)
    return bytes(out)

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("manifest"); ap.add_argument("src"); ap.add_argument("out")
    ap.add_argument("--residual", action="store_true"); ap.add_argument("--jobs", type=int, default=3)
    a = ap.parse_args()
    rows = [l.rstrip("\n").split("\t") for l in open(a.manifest)]
    SIZES = (32, 64, 128)
    seen = {T: HashMap() for T in SIZES}  # tile hash -> global id (first sighting order)
    prev_map = {}                 # (w, h) -> previous frame's 64 px tile hashes
    exact, hashes = set(), []
    tmp = tempfile.mkdtemp(prefix="dedup-", dir=os.path.dirname(os.path.abspath(a.out)))
    ex = ThreadPoolExecutor(a.jobs)
    futs = []

    prior = {}
    side = a.out + ".residual"  # every finished encode, so a crash loses none
    for fn in (a.out, side):  # resume: reuse residual sizes already measured
        if os.path.exists(fn):
            for l in open(fn):
                r = json.loads(l)
                if "residual_bytes" in r: prior[r["idx"]] = r["residual_bytes"]
    side_f = open(side, "a")
    gate = threading.BoundedSemaphore(a.jobs * 2)  # few residual PNGs on disk at once

    def encode(idx, path, row):
        out = path[:-4] + ".jxl"
        try:
            for attempt in range(4):  # earlyoom may kill an encode under memory pressure
                r = subprocess.run(["cjxl", "--quiet", "--num_threads=1", "-d", "0", "-e", "7", path, out])
                if r.returncode == 0: break
                time.sleep(20)
            if r.returncode == 0:
                row["residual_bytes"] = os.path.getsize(out)
                side_f.write(json.dumps({"idx": idx, "residual_bytes": row["residual_bytes"]}) + "\n"); side_f.flush()
            else: row["residual_error"] = r.returncode
        finally:
            for f in (path, out):
                if os.path.exists(f): os.remove(f)
            gate.release()
        return row

    for idx, (taken, b, w, h, name) in enumerate(rows):
        im = Image.open(os.path.join(a.src, name)).convert("RGB")
        arr = np.asarray(im)
        row = {"idx": idx, "w": int(w), "h": int(h), "orig": int(b)}
        px = hashlib.blake2b(arr.tobytes(), digest_size=16).digest()
        row["exact"] = px in exact; exact.add(px)
        d = dhash(im)
        row["dhash_prev"] = bin(d ^ hashes[-1]).count("1") if hashes else 64
        row["dhash_min"] = min((bin(d ^ x).count("1") for x in hashes), default=64)
        hashes.append(d)
        for T in SIZES:
            t = tiles(arr, T)
            hs = tile_hashes(t)
            # a tile is new if no earlier frame had it (repeats inside this frame still count as new)
            prev_ids = seen[T].lookup(hs)
            new = prev_ids < 0
            row[f"new_t{T}"] = round(float(new.mean()), 4)
            if T == 64:
                t64, h64, new64, ids64 = t, hs, new, prev_ids
                flat = t.reshape(t.shape[0], t.shape[1], -1, 3)
                row["flat64"] = round(float((flat == flat[:, :, :1]).all(axis=(2, 3)).mean()), 4)
            u = np.unique(hs[new])
            seen[T].add(u, np.arange(len(seen[T]), len(seen[T]) + len(u)))
        if a.residual:
            pm = prev_map.get((w, h))
            res = t64.copy()
            cols = t64.shape[1]
            same = pm is not None and len(pm) == len(h64)
            refs = np.zeros(len(h64), np.int64)
            old = ~new64
            if same:
                refs[old & (pm == h64)] = 1
            far = old & (refs == 0)
            refs[far] = 2 + ids64[far]
            res[old.reshape(res.shape[0], cols)] = 0
            prev_map[(w, h)] = h64
            refs = refs.tolist()
            row["map_bytes"] = len(lzma.compress(varints(refs), preset=9))
            H, W = res.shape[0] * 64, res.shape[1] * 64
            img = res.swapaxes(1, 2).reshape(H, W, 3)[: int(h), : int(w)]
            if idx in prior:
                row["residual_bytes"] = prior[idx]; futs.append(ex.submit(lambda r: r, row))
            else:
                gate.acquire()
                p = os.path.join(tmp, f"{idx:04d}.png")
                Image.fromarray(img).save(p, compress_level=1)
                futs.append(ex.submit(encode, idx, p, row))
        else:
            futs.append(ex.submit(lambda r: r, row))
        if idx % 100 == 0: print(idx, row, file=sys.stderr, flush=True)
    out_tmp = a.out + ".new"
    with open(out_tmp, "w") as fo:
        for f in futs: fo.write(json.dumps(f.result()) + "\n")
    os.replace(out_tmp, a.out)
    ex.shutdown()
    os.rmdir(tmp)

if __name__ == "__main__":
    main()
