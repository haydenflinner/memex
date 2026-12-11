#!/usr/bin/env python3
"""Crop small facsimile evidence plates from Palmer's history PDF.

The source PDF stays outside git. This script renders only the named pages
with pdftoppm, crops PPM bytes in memory, writes deterministic PNGs, and
records SHA-256 digests in facsimile-manifest.json. No Pillow dependency.
"""
import hashlib, json, os, struct, subprocess, sys, zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PDF = Path(os.environ.get('PRINTING_HISTORY_PDF', '/Users/wow/code/dsa/data/history-of-printing.pdf'))
PDF_SHA256 = '6148c47368d1b7367af65fd83b19ca2aa06ec7ba4f28a3d12e9bafeb506896b0'
OUT = ROOT / 'host' / 'web' / 'lessons' / 'typesetting'
DPI = 72

# page, x, y, width, height in pixels at 72 dpi; y is from the scan's top.
CROPS = {
    'palmer-p049-colophon-rubric.png': (49, 35, 550, 520, 118),
    'palmer-p114-initials-rubrics.png': (114, 205, 158, 402, 535),
    'palmer-p197-running-head.png': (197, 58, 82, 400, 92),
    'palmer-p197-signature-catchword.png': (197, 58, 605, 410, 92),
    'palmer-p225-durer-device.png': (225, 62, 425, 330, 105),
    'palmer-p279-chapter-opening.png': (279, 25, 275, 540, 345),
    'palmer-p285-signature-catchword.png': (285, 58, 605, 430, 82),
    'palmer-p321-furniture-absent.png': (321, 58, 150, 420, 150),
}

def sha256_bytes(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()

def read_ppm(path: Path):
    data = path.read_bytes()
    if not data.startswith(b'P6'):
        raise ValueError(f'{path}: not a P6 ppm')
    i = 2
    vals = []
    while len(vals) < 3:
        while data[i:i+1].isspace(): i += 1
        if data[i:i+1] == b'#':
            while data[i:i+1] != b'\n': i += 1
            continue
        j = i
        while not data[j:j+1].isspace(): j += 1
        vals.append(int(data[i:j])); i = j
    while data[i:i+1].isspace(): i += 1
    w, h, maxv = vals
    if maxv != 255: raise ValueError(f'{path}: maxval {maxv}')
    return w, h, data[i:i+w*h*3]

def write_png(path: Path, w: int, h: int, rgb: bytes):
    # One filter-0 row per scanline. zlib is deterministic for a fixed input;
    # no timestamp or toolchain metadata enters the file.
    raw = b''.join(b'\0' + rgb[y*w*3:(y+1)*w*3] for y in range(h))
    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack('>I', len(body)) + kind + body + struct.pack('>I', zlib.crc32(kind + body) & 0xffffffff)
    png = (b'\x89PNG\r\n\x1a\n'
        + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 2, 0, 0, 0))
        + chunk(b'IDAT', zlib.compress(raw, 9))
        + chunk(b'IEND', b''))
    path.write_bytes(png)

def crop(rgb: bytes, sw: int, x: int, y: int, w: int, h: int) -> bytes:
    rows = []
    for yy in range(y, y+h):
        start = (yy*sw + x)*3
        rows.append(rgb[start:start+w*3])
    return b''.join(rows)

def render_page(page: int, work: Path):
    prefix = work / f'p{page}'
    subprocess.run(['pdftoppm', '-f', str(page), '-l', str(page), '-r', str(DPI), str(PDF), str(prefix)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    hits = sorted(work.glob(f'p{page}-*.ppm'))
    if len(hits) != 1: raise RuntimeError(f'page {page}: expected one ppm, got {hits}')
    try: return read_ppm(hits[0])
    finally: hits[0].unlink(missing_ok=True)

def main():
    if not PDF.exists():
        raise SystemExit(f'missing source PDF (outside git): {PDF}')
    got = hashlib.sha256(PDF.read_bytes()).hexdigest()
    if got != PDF_SHA256:
        raise SystemExit(f'source PDF sha256 mismatch: got {got}, want {PDF_SHA256}')
    OUT.mkdir(parents=True, exist_ok=True)
    work = OUT / '.work'
    work.mkdir(exist_ok=True)
    manifest = {'source': 'history-of-printing.pdf (outside git)', 'sourceSha256': PDF_SHA256, 'dpi': DPI, 'crops': {}}
    try:
        for name, (page, x, y, w, h) in CROPS.items():
            sw, sh, rgb = render_page(page, work)
            if x < 0 or y < 0 or x+w > sw or y+h > sh:
                raise RuntimeError(f'{name}: crop {(x,y,w,h)} outside page {(sw,sh)}')
            part = crop(rgb, sw, x, y, w, h)
            target = OUT / name
            write_png(target, w, h, part)
            digest = sha256_bytes(target.read_bytes())
            manifest['crops'][name] = {'page': page, 'x': x, 'y': y, 'width': w, 'height': h, 'sha256': digest}
            print(f'{name}: {w}x{h} sha256 {digest}')
    finally:
        for p in work.glob('*.ppm'): p.unlink()
        try: work.rmdir()
        except OSError: pass
    (OUT / 'facsimile-manifest.json').write_text(json.dumps(manifest, indent=2, sort_keys=True) + '\n')

if __name__ == '__main__': main()
