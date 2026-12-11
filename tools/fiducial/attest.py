"""Print-to-verify spike: a paper page that names a program by its content hash.

  print   ARTIFACT OUT.pdf   blake3 the artifact, typeset a page with the hash as
                             text and QR, and four tag36h11 corner tags (typst)
  photo   PAGE.png OUT.png   simulate a camera photo of the printed page
  verify  PHOTO RUNNING      find the corner tags (NAPA), rectify the page, read
                             the QR (zxing-cpp), compare with blake3(RUNNING)

The hash is the identity, so a photocopy or a photo of the page still attests.
The same page can be the deploy order: a device that reads it fetches the
artifact by hash from the blob store and checks the hash before it runs it.
"""
import json, subprocess, sys, time
from pathlib import Path

import blake3, cv2, numpy as np, segno, zxingcpp
from napa_vision import NapaDetector

# Upper case keeps the payload in QR alphanumeric mode (5.5 bits a character
# instead of 8): the full 256-bit hash fits version 4 at ECC M, 33 modules,
# so each module prints at 2.1 mm in a 70 mm code. Lower case "nina:blake3:"
# forced byte mode and version 7 (1.55 mm modules), which blur killed first.
SCHEME = "NINA:B3:"
DICT = cv2.aruco.getPredefinedDictionary(cv2.aruco.DICT_APRILTAG_36h11)
CORNER_IDS = (0, 1, 2, 3)  # top-left, top-right, bottom-right, bottom-left
PAGE_MM = (210.0, 297.0)
TAG_MM, MARGIN_MM = 24.0, 12.0  # black-square side; offset of the tag's quiet zone


def digest(path):
    return blake3.blake3(Path(path).read_bytes()).hexdigest()


def tag_cells(tid):
    img = cv2.aruco.generateImageMarker(DICT, tid, 8, borderBits=1)
    return img < 128  # 8x8, True = black


def typst_cells(cells, x_mm, y_mm, cell_mm):
    out = []
    for r, row in enumerate(cells):
        for c, dark in enumerate(row):
            if dark:
                out.append(f"#place(dx: {x_mm + c * cell_mm:.3f}mm, dy: {y_mm + r * cell_mm:.3f}mm, "
                           f"rect(width: {cell_mm + 0.02:.3f}mm, height: {cell_mm + 0.02:.3f}mm, fill: black))")
    return "\n".join(out)


def tag_origins():
    W, H = PAGE_MM; q = TAG_MM / 8  # one quiet cell around each tag
    m = MARGIN_MM + q
    return {0: (m, m), 1: (W - m - TAG_MM, m), 2: (W - m - TAG_MM, H - m - TAG_MM), 3: (m, H - m - TAG_MM)}


def cmd_print(artifact, out_pdf):
    h = digest(artifact)
    payload = SCHEME + h.upper()
    qr = segno.make(payload, error="m", boost_error=False)
    mods = np.array(qr.matrix, bool)
    qr_mm = 70.0; cell = qr_mm / mods.shape[0]
    qx, qy = (PAGE_MM[0] - qr_mm) / 2, 120.0
    tags = "\n".join(typst_cells(tag_cells(t), *tag_origins()[t], TAG_MM / 8) for t in CORNER_IDS)
    name = Path(artifact).name.replace("_", "\\_")
    src = f"""#set page(width: {PAGE_MM[0]}mm, height: {PAGE_MM[1]}mm, margin: 0mm)
#set text(font: "New Computer Modern", size: 11pt)
{tags}
#place(dx: 45mm, dy: 52mm, block(width: 120mm)[
  #text(size: 20pt, weight: "bold")[Running program]
  #v(2mm)
  `{name}` \\
  #text(size: 8.5pt)[blake3 #raw("{h[:32]}") \\ #h(13.5mm) #raw("{h[32:]}")]
  #v(2mm)
  #text(size: 9pt)[Hold this page up to the robot. It reads the code below and compares it with
  the hash of the program it runs. A copy or a photo of this page attests the same.]
])
{typst_cells(mods, qx, qy, cell)}
#place(dx: 45mm, dy: 198mm, block(width: 120mm)[#text(size: 8pt)[#raw("{payload}")]])
"""
    typ = Path(out_pdf).with_suffix(".typ"); typ.write_text(src)
    subprocess.run(["typst", "compile", str(typ), str(out_pdf)], check=True)
    png = Path(out_pdf).with_suffix(".png")
    subprocess.run(["typst", "compile", "--format", "png", "--ppi", "150", str(typ), str(png)], check=True)
    print(json.dumps({"artifact": str(artifact), "blake3": h, "qr_version": qr.version, "pdf": str(out_pdf), "png": str(png)}))


def cmd_photo(page_png, out_png, seed=0, strength=1.0):
    rng = np.random.default_rng(seed)
    page = cv2.imread(str(page_png), cv2.IMREAD_GRAYSCALE).astype(np.float32)
    ph, pw = page.shape
    W, H = 1920, 1080  # a phone/robot camera frame
    desk = cv2.resize(rng.uniform(60, 120, (6, 10)).astype(np.float32), (W, H), interpolation=cv2.INTER_CUBIC)
    s = H * rng.uniform(0.75, 0.95) / ph  # the page fills most of the frame height
    cx, cy = W / 2 + rng.uniform(-200, 200), H / 2 + rng.uniform(-40, 40)
    ang = np.deg2rad(rng.uniform(-25, 25) * strength)
    hw, hh = pw * s / 2, ph * s / 2
    pts = []
    for u, v in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
        x, y = u * hw, v * hh
        x += rng.uniform(-0.12, 0.12) * hw * strength; y += rng.uniform(-0.08, 0.08) * hh * strength  # tilt
        pts.append([cx + x * np.cos(ang) - y * np.sin(ang), cy + x * np.sin(ang) + y * np.cos(ang)])
    M = cv2.getPerspectiveTransform(np.float32([[0, 0], [pw, 0], [pw, ph], [0, ph]]), np.float32(pts))
    warped = cv2.warpPerspective(page, M, (W, H), borderValue=-1)
    img = np.where(warped >= 0, warped, desk)
    yy, xx = np.mgrid[0:H, 0:W]  # uneven light: a lamp to one side
    lamp = 0.55 + 0.45 * np.exp(-(((xx - rng.uniform(0, W)) ** 2 + (yy - rng.uniform(0, H)) ** 2) / (2 * 900.0 ** 2)))
    img = img * lamp
    img = cv2.GaussianBlur(img, (0, 0), 0.6 + 1.4 * strength)
    img = img + rng.normal(0, 3 + 5 * strength, img.shape)
    img = np.clip(img, 0, 255).astype(np.uint8)
    ok, enc = cv2.imencode(".jpg", img, [cv2.IMWRITE_JPEG_QUALITY, int(70 - 40 * min(strength, 1.2))])
    cv2.imwrite(str(out_png), cv2.imdecode(enc, cv2.IMREAD_GRAYSCALE))


def read_hash(photo):
    img = cv2.imread(str(photo), cv2.IMREAD_GRAYSCALE)
    t0 = time.perf_counter()
    tags = {o.tag_id: np.asarray(o.corners, float).reshape(-1, 2) for o in NapaDetector().detect(img)}
    t_tags = time.perf_counter() - t0
    note = {"tags_found": sorted(tags), "tag_ms": round(t_tags * 1e3, 2)}
    # Rectify with the four tag centres when all four are seen: the QR then
    # reads square-on whatever the camera angle.
    if all(t in tags for t in CORNER_IDS):
        src = np.float32([tags[t].mean(0) for t in CORNER_IDS])
        o = tag_origins(); k = 4.0  # px per mm in the rectified page
        dst = np.float32([[(o[t][0] + TAG_MM / 2) * k, (o[t][1] + TAG_MM / 2) * k] for t in CORNER_IDS])
        Hm = cv2.getPerspectiveTransform(src, dst)
        flat = cv2.warpPerspective(img, Hm, (int(PAGE_MM[0] * k), int(PAGE_MM[1] * k)))
        hits = zxingcpp.read_barcodes(flat, formats=zxingcpp.BarcodeFormat.QRCode)
        note["rectified"] = True
    else:
        hits = []
        note["rectified"] = False
    if not hits:  # no tags, or the rectified read failed: read the raw photo
        hits = zxingcpp.read_barcodes(img, formats=zxingcpp.BarcodeFormat.QRCode)
        note["raw_read"] = True
    note["total_ms"] = round((time.perf_counter() - t0) * 1e3, 2)
    text = next((h.text for h in hits if h.text.startswith(SCHEME)), None)
    return (text[len(SCHEME):].lower() if text else None), note


def cmd_verify(photo, running):
    printed, note = read_hash(photo)
    have = digest(running)
    verdict = "no-code" if printed is None else ("MATCH" if printed == have else "MISMATCH")
    print(json.dumps({"verdict": verdict, "printed": printed, "running": have, **note}))
    return verdict


def cmd_sweep(page_png, running, seeds="16"):
    """Photo strength x seed: tag-rectified read vs zxing on the raw photo."""
    rows = []
    want = digest(running)
    for strength in (0.5, 1.0, 1.5, 2.0, 2.5):
        r = {"strength": strength, "n": 0, "four_tags": 0, "verified": 0, "raw_only": 0}
        for seed in range(int(seeds)):
            shot = Path("out/sweep.png"); cmd_photo(page_png, shot, 1000 + seed, strength)
            got, note = read_hash(shot)
            img = cv2.imread(str(shot), cv2.IMREAD_GRAYSCALE)
            raw = zxingcpp.read_barcodes(img, formats=zxingcpp.BarcodeFormat.QRCode)
            r["n"] += 1; r["four_tags"] += len(note["tags_found"]) == 4
            r["verified"] += got == want
            r["raw_only"] += any(h.text == SCHEME + want.upper() for h in raw)
        rows.append(r); print(json.dumps(r), flush=True)


if __name__ == "__main__":
    cmd, *a = sys.argv[1:]
    {"print": lambda: cmd_print(*a), "photo": lambda: cmd_photo(a[0], a[1], int(a[2]) if len(a) > 2 else 0, float(a[3]) if len(a) > 3 else 1.0),
     "verify": lambda: cmd_verify(*a), "sweep": lambda: cmd_sweep(*a)}[cmd]()
