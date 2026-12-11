"""Synthetic hard-image AprilTag (tag36h11) benchmark: NAPA vs WPILib vs pupil vs OpenCV ArUco.

Every detector runs single-threaded on the same 1280x720 greyscale frames, interleaved per
frame so machine load spreads evenly. Ground truth: ids and the black-border corners.
"""
import json, sys, time, statistics as st
import numpy as np, cv2

rng = np.random.default_rng(20261205)
W, H = 1280, 720
DICT = cv2.aruco.getPredefinedDictionary(cv2.aruco.DICT_APRILTAG_36h11)


def tag_img(tid, cell=12):
    core = cv2.aruco.generateImageMarker(DICT, tid, 8 * cell, borderBits=1)  # 8x8 cells
    out = np.full((10 * cell, 10 * cell), 255, np.uint8)
    out[cell:9 * cell, cell:9 * cell] = core
    return out, cell


def background():
    small = rng.uniform(40, 215, (9, 16)).astype(np.float32)
    bg = cv2.resize(small, (W, H), interpolation=cv2.INTER_CUBIC)
    for _ in range(rng.integers(6, 18)):  # clutter: dark/light boxes and lines
        x, y = rng.integers(0, W), rng.integers(0, H)
        w, h = rng.integers(10, 160), rng.integers(10, 160)
        cv2.rectangle(bg, (int(x), int(y)), (int(x + w), int(y + h)), float(rng.uniform(0, 255)), int(rng.choice([-1, 2, 4])))
    return bg


def place(bg, tid, size, tilt):
    img, cell = tag_img(tid)
    s = img.shape[0]
    cx, cy = rng.uniform(size, W - size), rng.uniform(size, H - size)
    ang = rng.uniform(0, 2 * np.pi)
    half = size * 10 / 8 / 2  # size = black-square side in px; image adds a white cell each side
    pts = []
    for k, (u, v) in enumerate([(-1, -1), (1, -1), (1, 1), (-1, 1)]):
        jitter = rng.uniform(-tilt, tilt, 2) * half
        x = u * half + jitter[0]; y = v * half + jitter[1]
        pts.append([cx + x * np.cos(ang) - y * np.sin(ang), cy + x * np.sin(ang) + y * np.cos(ang)])
    dst = np.float32(pts)
    src = np.float32([[0, 0], [s, 0], [s, s], [0, s]])
    M = cv2.getPerspectiveTransform(src, dst)
    warped = cv2.warpPerspective(img.astype(np.float32), M, (W, H), flags=cv2.INTER_LINEAR, borderValue=-1)
    mask = warped >= 0
    bg[mask] = warped[mask]
    a, b = cell - 0.5, 9 * cell - 0.5  # pixel-centre convention: the border edge lies between pixels
    inner = np.float32([[a, a], [b, a], [b, b], [a, b]]).reshape(-1, 1, 2)
    gt = cv2.perspectiveTransform(inner, M).reshape(-1, 2)
    return gt


def degrade(f, cond):
    if cond == "blur":
        f = cv2.GaussianBlur(f, (0, 0), rng.uniform(1.5, 2.8))
    elif cond == "motion":
        k = int(rng.integers(7, 15)); ker = np.zeros((k, k), np.float32); ker[k // 2, :] = 1 / k
        R = cv2.getRotationMatrix2D((k / 2, k / 2), rng.uniform(0, 180), 1)
        ker = cv2.warpAffine(ker, R, (k, k)); ker /= ker.sum(); f = cv2.filter2D(f, -1, ker)
    elif cond == "noise_lowcontrast":
        f = 110 + (f - 128) * rng.uniform(0.18, 0.3) + rng.normal(0, rng.uniform(6, 10), f.shape)
    elif cond == "dark":
        f = 255 * (np.clip(f, 0, 255) / 255) ** 2.2 * rng.uniform(0.12, 0.25) + rng.normal(0, 2.5, f.shape)
    elif cond == "jpeg":
        f = cv2.GaussianBlur(f, (0, 0), 0.8)
    elif cond == "glare":
        yy, xx = np.mgrid[0:H, 0:W]
        gx, gy = rng.uniform(0, W), rng.uniform(0, H)
        f = f + 230 * np.exp(-(((xx - gx) ** 2 + (yy - gy) ** 2) / (2 * rng.uniform(80, 200) ** 2)))
    f = np.clip(f, 0, 255).astype(np.uint8)
    if cond == "jpeg":
        ok, enc = cv2.imencode(".jpg", f, [cv2.IMWRITE_JPEG_QUALITY, int(rng.integers(8, 20))])
        f = cv2.imdecode(enc, cv2.IMREAD_GRAYSCALE)
    return f


CONDS = {  # name: (tag size range px, tilt)
    "clean": ((30, 120), 0.15),
    "small": ((12, 22), 0.1),
    "steep": ((40, 110), 0.45),
    "blur": ((24, 80), 0.15),
    "motion": ((30, 90), 0.15),
    "noise_lowcontrast": ((24, 80), 0.15),
    "dark": ((24, 80), 0.15),
    "jpeg": ((18, 60), 0.15),
    "glare": ((30, 90), 0.15),
}


def make(n_per):
    frames = []
    for cond, ((lo, hi), tilt) in CONDS.items():
        for _ in range(n_per):
            bg = background(); gts = []
            ids = rng.choice(587, size=int(rng.integers(1, 5)), replace=False)
            for tid in ids:
                gts.append((int(tid), place(bg, int(tid), rng.uniform(lo, hi), tilt)))
            frames.append((cond, degrade(bg, cond), gts))
    return frames


def detectors():
    from napa_vision import NapaDetector
    import robotpy_apriltag as ra
    from pupil_apriltags import Detector as Pupil

    napa = NapaDetector(); napa16 = NapaDetector(min_tag_px=16)
    def nap(d):
        return lambda f: [(o.tag_id, np.asarray(o.corners, float).reshape(-1, 2)) for o in d.detect(f)]

    def wpi(dec):
        d = ra.AprilTagDetector(); d.addFamily("tag36h11", 1)
        c = d.getConfig(); c.numThreads = 1; c.quadDecimate = dec; d.setConfig(c)
        def run(f):
            out = []
            for t in d.detect(f):
                out.append((t.getId(), np.array([[t.getCorner(i).x, t.getCorner(i).y] for i in range(4)])))
            return out
        return run

    pu = Pupil(families="tag36h11", nthreads=1, quad_decimate=1.0)
    def pup(f):
        return [(t.tag_id, np.asarray(t.corners)) for t in pu.detect(f)]

    ar = cv2.aruco.ArucoDetector(DICT, cv2.aruco.DetectorParameters())
    def aru(f):
        c, ids, _ = ar.detectMarkers(f)
        return [] if ids is None else [(int(i), cc.reshape(-1, 2)) for i, cc in zip(ids.ravel(), c)]

    return {
        "napa (defaults)": nap(napa),
        "napa min_tag_px=16": nap(napa16),
        "wpilib apriltag (decimate 2, default)": wpi(2.0),
        "wpilib apriltag (full res)": wpi(1.0),
        "pupil-apriltags (full res)": pup,
        "opencv aruco APRILTAG_36h11": aru,
    }


def corner_err(det, gt):
    best = 1e9
    for r in range(4):
        for dd in (det, det[::-1]):
            best = min(best, np.max(np.linalg.norm(np.roll(dd, r, 0) - gt, axis=1)))
    return best


def main():
    n_per = int(sys.argv[1]) if len(sys.argv) > 1 else 30
    frames = make(n_per)
    dets = detectors()
    for f in frames[:3]:  # warm-up
        for d in dets.values(): d(f[1])
    R = {k: {"ms": [], "by": {}, "wrong": 0, "cerr": []} for k in dets}
    for cond, f, gts in frames:
        for name, d in dets.items():
            t0 = time.perf_counter(); out = d(f); ms = (time.perf_counter() - t0) * 1e3
            r = R[name]; r["ms"].append(ms)
            b = r["by"].setdefault(cond, [0, 0])
            gt_ids = {t: g for t, g in gts}
            b[1] += len(gts)
            seen = set()
            for tid, c in out:
                if tid in gt_ids and tid not in seen:
                    ctr = gt_ids[tid].mean(0)
                    if np.linalg.norm(c.mean(0) - ctr) < 0.5 * np.linalg.norm(gt_ids[tid][0] - gt_ids[tid][2]):
                        seen.add(tid); b[0] += 1; r["cerr"].append(corner_err(c, gt_ids[tid])); r.setdefault("cerr_c", []).append(corner_err(c, gt_ids[tid] + 0.5)); continue
                r["wrong"] += 1
    total = sum(len(g) for _, _, g in frames)
    rows = []
    for name, r in R.items():
        found = sum(v[0] for v in r["by"].values())
        ms = sorted(r["ms"])
        rows.append({
            "detector": name, "found": found, "total": total, "wrong": r["wrong"],
            "median_ms": round(st.median(ms), 2), "p95_ms": round(ms[int(0.95 * len(ms)) - 1], 2),
            "corner_err_median_px": round(float(np.median(r["cerr"])), 3) if r["cerr"] else None,
            "corner_err_median_px_cornerconv": round(float(np.median(r["cerr_c"])), 3) if r.get("cerr_c") else None,
            "by_cond": {c: f"{v[0]}/{v[1]}" for c, v in r["by"].items()},
        })
    print(json.dumps({"frames": len(frames), "tags": total, "rows": rows}, indent=1))


if __name__ == "__main__":
    main()
