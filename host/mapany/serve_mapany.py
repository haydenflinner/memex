#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy", "pillow", "trimesh", "scipy"]
# ///
"""MapAnything reconstruction companion for the Nina web host.

  cd host/mapany && uv run serve_mapany.py        # http://127.0.0.1:8769
  MAPANY_HOST=0.0.0.0 uv run serve_mapany.py      # the LAN box: phones can POST
  MAPANY_STUB=1 uv run serve_mapany.py            # no model: deterministic stub GLB
  MAPANY_MODEL=facebook/map-anything uv run …     # CC-BY-NC research weights
  MAPANY_POSES=1 uv run …                          # feed geos as cam2world priors

GET    /health            {"ok":true,"service":"mapany","model":"…","ready":bool,
                           "busy":bool,"device":"cuda|mps|cpu","stub":bool,"jobs":n}
POST   /scan              {"name":"yard","images":["<b64 or data-url jpeg/png>",…],
                           "videos":["<b64 mp4>",…],
                           "geos":[[lat,lon,alt|null,dir?]|null,…]}
                        → {"ok":true,"job":"j_abc123"}
GET    /jobs/<id>         {"ok":true,"phase":"queued|decode|video|infer|mesh|done|error",
                           "views":n,"ms":1234,"error":null,"stub":bool}
GET    /jobs/<id>/result  → 200 model/gltf-binary GLB bytes, JSON error otherwise
DELETE /jobs/<id>         drop the job and its result bytes

Same wire style as host/diff/serve_diff.py, except a scan is a job: the
browser POSTs the photo set once, then polls /jobs/<id> for the phase
a `scan` card's chip shows, and GETs the result when it lands. Jobs
serialise on one worker thread, the GPU FIFO a page of scan cards
wants anyway.

Model weights are fetched from Hugging Face on first use
(`HF_HOME`/`HF_TOKEN` honoured). The Apache-2.0 weights are the
default; `facebook/map-anything` is the stronger CC-BY-NC research
variant. `geos` rows ride per request image: lat/lon position, the
EXIF altitude when the camera wrote one, and `dir` — the EXIF
GPSImgDirection compass bearing, when present. With `MAPANY_POSES=1`
they become OpenCV cam2world priors in a local ENU frame (level-phone
assumption; EXIF carries no pitch) and condition `infer` — the
reconstruction comes out metric and gravity-aligned. Off by default:
frame conventions need a real-weights run to confirm. View 0 must
carry a pose or none are fed (the API's reference-frame rule).

  uv run serve_mapany.py --selftest               # pose-math sanity, no weights
"""

from __future__ import annotations

import base64
import io
import json
import os
import queue
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

PORT = int(os.environ.get("MAPANY_PORT", "8769"))
HOST = os.environ.get("MAPANY_HOST", "127.0.0.1")
MODEL = os.environ.get("MAPANY_MODEL", "facebook/map-anything-apache")
STUB = os.environ.get("MAPANY_STUB", "") == "1"
MAX_BODY = int(os.environ.get("MAPANY_MAX_BODY_MB", "256")) << 20
JOB_TTL = 30 * 60  # seconds a finished job's GLB is kept
VIDEO_FRAMES = int(os.environ.get("MAPANY_VIDEO_FRAMES", "24"))
POSES = os.environ.get("MAPANY_POSES", "0") != "0"

_lock = threading.Lock()      # model load + GPU inference
_model = None
_ready = False
_load_err: str | None = None
_device = "none"

# The job table. One worker thread drains _queue FIFO; _jobs holds
# every job until the TTL sweep reclaims finished ones.
_jobs: dict[str, dict] = {}
_queue: queue.Queue = queue.Queue()
_jobs_lock = threading.Lock()


def _job_new(name: str, total: int) -> dict:
    j = {
        "id": f"j_{uuid.uuid4().hex[:12]}",
        "name": name,
        "phase": "queued",
        "views": total,
        "ms": 0,
        "error": None,
        "stub": STUB or not _ready,
        "result": None,
        "created": time.time(),
        "done_at": None,
    }
    with _jobs_lock:
        _jobs[j["id"]] = j
    return j


def _job_phase(j: dict, phase: str) -> None:
    j["phase"] = phase
    print(f"[mapany] {j['id']} {phase} ({j['name']}, {j['views']} views)", flush=True)


def _job_public(j: dict) -> dict:
    return {
        "ok": True,
        "job": j["id"],
        "phase": j["phase"],
        "views": j["views"],
        "ms": j["ms"],
        "error": j["error"],
        "stub": j["stub"],
    }


def _device_pick() -> str:
    try:
        from mapanything.utils.device import get_device

        return str(get_device())
    except Exception:
        try:
            import torch

            if torch.cuda.is_available():
                return "cuda"
            if getattr(torch.backends, "mps", None) and torch.backends.mps.is_available():
                return "mps"
        except Exception:
            pass
        return "cpu"


def ensure_loaded() -> None:
    global _model, _ready, _load_err, _device
    if _ready:
        return
    with _lock:
        if _ready:
            return
        try:
            t0 = time.time()
            _device = _device_pick()
            print(f"[mapany] loading {MODEL} on {_device}…", flush=True)
            os.environ.setdefault("PYTORCH_CUDA_ALLOC_CONF", "expandable_segments:True")
            from mapanything.models import MapAnything

            _model = MapAnything.from_pretrained(MODEL).to(_device)
            _ready = True
            print(f"[mapany] ready in {time.time() - t0:.1f}s", flush=True)
        except Exception as e:
            _load_err = str(e)
            print(f"[mapany] load failed: {e}", flush=True)


def _b64_bytes(raw: str) -> bytes | None:
    s = str(raw or "").strip()
    if not s:
        return None
    b64 = s.partition(",")[2] if s.startswith("data:") else s
    try:
        return base64.b64decode(b64)
    except Exception:
        return None


def _video_frames(path: Path, out_dir: Path, want: int) -> int:
    """Evenly-spaced frames out of a clip → JPEG files in out_dir.
    Needs imageio[ffmpeg]; a clip that can't be read contributes zero
    frames and the job reports it in the error, not a crash."""
    try:
        import imageio.v3 as iio
        import imageio_ffmpeg  # noqa: F401 — presence check, the wheel ships ffmpeg
        import numpy as np
        from PIL import Image
    except Exception as e:
        raise RuntimeError(f"video needs imageio-ffmpeg (uv run --with imageio-ffmpeg): {e}")
    meta = iio.immeta(path)
    n = int(meta.get("nframes") or 0)
    fps = float(meta.get("fps") or 0)
    dur = float(meta.get("duration") or 0)
    total = n if n and n < 10**6 else int(dur * fps) if dur and fps else 0
    idxs = None
    if total > want:
        idxs = set(int(i * total / want) for i in range(want))
    got = 0
    for i, frame in enumerate(iio.imiter(path)):
        if idxs is not None and i not in idxs:
            continue
        Image.fromarray(np.asarray(frame)).save(out_dir / f"vf_{got:03d}.jpg", quality=90)
        got += 1
        if idxs is None and got >= want:
            break
        if idxs is not None and got >= len(idxs):
            break
    return got


def _geo_records(geos: list) -> dict:
    """Wire rows [lat, lon, alt|null, dir?] → {request_idx: record}.

    A null third slot lets `dir` ride without an altitude, so a row's
    length is not positional-proof — types are."""
    out = {}
    for i, g in enumerate(geos or []):
        if not isinstance(g, (list, tuple)) or len(g) < 2 or g[0] is None:
            continue
        try:
            rec = {"lat": float(g[0]), "lon": float(g[1])}
        except (TypeError, ValueError):
            continue
        if not (-90 <= rec["lat"] <= 90 and -180 <= rec["lon"] <= 180):
            continue
        if len(g) > 2 and isinstance(g[2], (int, float)):
            rec["alt"] = float(g[2])
        if len(g) > 3 and isinstance(g[3], (int, float)):
            rec["dir"] = float(g[3]) % 360.0
        out[i] = rec
    return out


def _enu_poses(geo_by_view: dict, n_views: int):
    """{view: geo record} → {view: 4×4 OpenCV cam2world} in a local
    ENU frame (x east, y north, z up) around the median geotag.

    Camera axes in ENU for bearing θ (deg, clockwise from north) and a
    level phone (EXIF has no pitch):
        forward = (sin θ, cos θ, 0)
        down    = (0, 0, -1)
        right   = down × forward = (cos θ, -sin θ, 0)
    Only views with a `dir` get a pose — a position with no heading is
    not a camera prior. Returns {} unless view 0 has one: the API needs
    the first view to anchor the reference frame."""
    import math
    import numpy as np

    views = [v for v, g in geo_by_view.items() if v < n_views and "dir" in g]
    if 0 not in views:
        return {}
    med = lambda xs: sorted(xs)[len(xs) // 2]
    lat0 = med([geo_by_view[v]["lat"] for v in views])
    lon0 = med([geo_by_view[v]["lon"] for v in views])
    alt0 = med([geo_by_view[v].get("alt", 0.0) for v in views])
    R_EARTH = 6371000.0
    poses = {}
    for v in views:
        g = geo_by_view[v]
        e = math.radians(g["lon"] - lon0) * math.cos(math.radians(lat0)) * R_EARTH
        n = math.radians(g["lat"] - lat0) * R_EARTH
        u = g.get("alt", alt0) - alt0
        th = math.radians(g["dir"])
        M = np.eye(4)
        M[:3, :3] = np.array(
            [
                [math.cos(th), 0.0, math.sin(th)],   # right
                [-math.sin(th), 0.0, math.cos(th)],  # down   (columns)
                [0.0, -1.0, 0.0],                    # forward
            ]
        )
        M[:3, 3] = (e, n, u)
        poses[v] = M
    return poses


def _reconstruct(img_dir: Path, j: dict, geo_by_view: dict | None = None) -> bytes:
    """The real path: images dir → metric mesh GLB via MapAnything."""
    import numpy as np
    import torch
    from mapanything.utils.image import load_images
    from mapanything.utils.viz import predictions_to_glb

    views = load_images(str(img_dir))
    j["views"] = len(views)
    if len(views) < 1:
        raise RuntimeError("no decodable views")
    poses = _enu_poses(geo_by_view or {}, len(views))
    if poses and POSES:
        for v, view in enumerate(views):
            if v in poses:
                view["camera_poses"] = torch.from_numpy(poses[v]).float().unsqueeze(0)
        print(f"[mapany] {j['id']} {len(poses)} ENU pose priors", flush=True)
    elif poses:
        print(f"[mapany] {j['id']} {len(poses)} pose priors available (MAPANY_POSES off)", flush=True)
    _job_phase(j, "infer")
    use_amp = os.environ.get("MAPANY_AMP", "1") != "0"
    with _lock, torch.inference_mode():
        preds = _model.infer(
            views,
            memory_efficient_inference=True,
            minibatch_size=None,
            use_amp=use_amp,
            amp_dtype="bf16",
            apply_mask=True,
            mask_edges=True,
            apply_confidence_mask=True,
            confidence_percentile=10,
        )
    _job_phase(j, "mesh")
    world_points, images, masks = [], [], []
    for pred in preds:
        pts = pred["pts3d"][0].cpu().numpy()
        mask = pred["mask"][0].squeeze(-1).cpu().numpy().astype(bool)
        img = pred["img_no_norm"][0].cpu().numpy()
        world_points.append(pts)
        images.append(img)
        masks.append(mask)
    scene = predictions_to_glb(
        {
            "world_points": np.stack(world_points, axis=0),
            "images": np.stack(images, axis=0),
            "final_masks": np.stack(masks, axis=0),
        },
        as_mesh=True,
    )
    return scene.export(file_type="glb")


def _stub_glb(j: dict, n_imgs: int) -> bytes:
    """A deterministic stand-in mesh so the whole card flow is
    verifiable without weights: one small box per view on a ground
    plate, tinted by order. `MAPANY_STUB=1` forces it; it also runs
    when `import mapanything` fails, with `stub:true` on the job so a
    reader knows the mesh is a stand-in, not a reconstruction."""
    import numpy as np
    import trimesh

    _job_phase(j, "infer")
    scene = trimesh.Scene()
    ground = trimesh.creation.box(extents=(2.4, 0.02, 2.4))
    ground.apply_translation((0, -0.01, 0))
    ground.visual.face_colors = (90, 110, 90, 255)
    scene.add_geometry(ground)
    n = max(1, n_imgs)
    for i in range(n):
        a = 2 * np.pi * i / n
        b = trimesh.creation.box(extents=(0.2, 0.2, 0.2))
        b.apply_translation((0.8 * np.cos(a), 0.11, 0.8 * np.sin(a)))
        b.visual.face_colors = (
            int(255 * (i + 1) / (n + 1)),
            200 - int(160 * i / max(1, n - 1)) if n > 1 else 120,
            90,
            255,
        )
        scene.add_geometry(b)
    time.sleep(0.15)  # give the poll loop a phase to see
    _job_phase(j, "mesh")
    return scene.export(file_type="glb")


def _run_job(j: dict, req: dict) -> None:
    t0 = time.time()
    tmp = Path(tempfile.mkdtemp(prefix=f"mapany-{j['id']}-"))
    try:
        _job_phase(j, "decode")
        img_dir = tmp / "imgs"
        img_dir.mkdir()
        n = 0
        # geos index request images; undecodable ones are skipped, so
        # the decoded view index needs its own map.
        geos = _geo_records(req.get("geos") or [])
        geo_by_view: dict = {}
        for i, raw in enumerate(req.get("images") or []):
            data = _b64_bytes(raw)
            if not data:
                continue
            (img_dir / f"img_{n:04d}.jpg").write_bytes(data)
            if i in geos:
                geo_by_view[n] = geos[i]
            n += 1
        vids = req.get("videos") or []
        if vids:
            _job_phase(j, "video")
            for k, raw in enumerate(vids):
                data = _b64_bytes(raw)
                if not data:
                    continue
                clip = tmp / f"clip_{k}.mp4"
                clip.write_bytes(data)
                try:
                    n += _video_frames(clip, img_dir, VIDEO_FRAMES)
                except Exception as e:
                    print(f"[mapany] {j['id']} video skipped: {e}", flush=True)
        j["views"] = n
        if geo_by_view:
            print(f"[mapany] {j['id']} {len(geo_by_view)} geotagged views", flush=True)
        if n < 1:
            raise RuntimeError("no decodable images — send JPEG/PNG stills (or a video + imageio-ffmpeg)")
        if j["stub"]:
            glb = _stub_glb(j, n)
        else:
            ensure_loaded()
            if not _ready or _model is None:
                j["stub"] = True  # honest stand-in when the model never loaded
                glb = _stub_glb(j, n)
            else:
                glb = _reconstruct(img_dir, j, geo_by_view)
        j["result"] = glb
        j["phase"] = "done"
        j["ms"] = int((time.time() - t0) * 1000)
        j["done_at"] = time.time()
        print(f"[mapany] {j['id']} done — {len(glb) >> 10}KB glb in {j['ms']}ms", flush=True)
    except Exception as e:
        j["phase"] = "error"
        j["error"] = str(e)[:500]
        j["ms"] = int((time.time() - t0) * 1000)
        j["done_at"] = time.time()
        print(f"[mapany] {j['id']} error: {e}", flush=True)
    finally:
        try:
            import shutil

            shutil.rmtree(tmp, ignore_errors=True)
        except Exception:
            pass


def _worker() -> None:
    while True:
        j, req = _queue.get()
        _run_job(j, req)


def _sweeper() -> None:
    while True:
        time.sleep(60)
        now = time.time()
        with _jobs_lock:
            for jid in [k for k, v in _jobs.items() if v["done_at"] and now - v["done_at"] > JOB_TTL]:
                del _jobs[jid]


class Handler(BaseHTTPRequestHandler):
    # r[impl scan.api] — /health, POST /scan, /jobs/<id> phase,
    # /jobs/<id>/result as model/gltf-binary.
    def log_message(self, fmt: str, *args) -> None:
        sys.stderr.write("[mapany] " + (fmt % args) + "\n")

    def _json(self, code: int, obj: dict) -> None:
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.send_header("access-control-allow-origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def _bin(self, code: int, data: bytes, mime: str) -> None:
        self.send_response(code)
        self.send_header("content-type", mime)
        self.send_header("content-length", str(len(data)))
        self.send_header("access-control-allow-origin", "*")
        self.end_headers()
        self.wfile.write(data)

    def do_OPTIONS(self) -> None:
        self.send_response(204)
        self.send_header("access-control-allow-origin", "*")
        self.send_header("access-control-allow-methods", "GET, POST, DELETE, OPTIONS")
        self.send_header("access-control-allow-headers", "content-type")
        self.end_headers()

    def do_GET(self) -> None:
        path = self.path.split("?", 1)[0]
        if path == "/health":
            self._json(
                200,
                {
                    "ok": True,
                    "service": "mapany",
                    "model": MODEL,
                    "ready": _ready,
                    "busy": not _queue.empty() or _lock.locked(),
                    "device": _device if (_ready or _load_err) else _device_pick_safe(),
                    "stub": STUB or not _ready,
                    "jobs": len(_jobs),
                    "error": _load_err,
                },
            )
            return
        m = path.split("/")
        # /jobs/<id> and /jobs/<id>/result
        if len(m) >= 3 and m[1] == "jobs":
            j = _jobs.get(m[2])
            if not j:
                return self._json(404, {"ok": False, "error": "no such job"})
            if len(m) == 4 and m[3] == "result":
                if j["phase"] == "error":
                    return self._json(500, {"ok": False, "error": j["error"]})
                if j["phase"] != "done" or j["result"] is None:
                    return self._json(409, {"ok": False, "phase": j["phase"], "error": "not done"})
                return self._bin(200, j["result"], "model/gltf-binary")
            return self._json(200, _job_public(j))
        return self._json(404, {"ok": False, "error": "not found"})

    def do_POST(self) -> None:
        path = self.path.split("?", 1)[0]
        if path != "/scan":
            return self._json(404, {"ok": False, "error": "not found"})
        n = int(self.headers.get("content-length", "0") or 0)
        if n > MAX_BODY:
            return self._json(413, {"ok": False, "error": "body too large"})
        raw = self.rfile.read(n) if n else b"{}"
        try:
            req = json.loads(raw.decode() or "{}")
        except json.JSONDecodeError:
            return self._json(400, {"ok": False, "error": "bad json"})
        imgs = req.get("images") or []
        vids = req.get("videos") or []
        if not imgs and not vids:
            return self._json(400, {"ok": False, "error": "scan needs images[] or videos[]"})
        total = len(imgs) + len(vids) * VIDEO_FRAMES
        j = _job_new(str(req.get("name") or "scan")[:80], max(1, total))
        _queue.put((j, req))
        self._json(200, {"ok": True, "job": j["id"], "stub": j["stub"]})

    def do_DELETE(self) -> None:
        path = self.path.split("?", 1)[0]
        m = path.split("/")
        if len(m) >= 3 and m[1] == "jobs":
            with _jobs_lock:
                j = _jobs.pop(m[2], None)
            if not j:
                return self._json(404, {"ok": False, "error": "no such job"})
            return self._json(200, {"ok": True})
        return self._json(404, {"ok": False, "error": "not found"})


def _device_pick_safe() -> str:
    try:
        return _device_pick()
    except Exception:
        return "none"


def _selftest() -> int:
    """Pose-math checks that need no model weights — the ENU frame,
    the bearing rotation, and the view-0 reference rule."""
    import numpy as np

    fails = 0

    def ok(name, cond, detail=""):
        nonlocal fails
        print(f"{'ok  ' if cond else 'FAIL'} {name}{'' if cond else ' — ' + str(detail)}")
        fails += 0 if cond else 1

    # North-facing camera at the frame origin: right=east, down=−up,
    # forward=north; translation at 0.
    p = _enu_poses({0: {"lat": 20.87, "lon": -105.44, "alt": 30.0, "dir": 0.0}}, 1)
    M = p[0]
    ok("north pose exists", 0 in p)
    ok("origin translation", np.allclose(M[:3, 3], 0), M[:3, 3])
    ok("forward is north", np.allclose(M[:3, 2], [0, 1, 0]), M[:3, 2])
    ok("right is east", np.allclose(M[:3, 0], [1, 0, 0]), M[:3, 0])
    ok("down is −up", np.allclose(M[:3, 1], [0, 0, -1]), M[:3, 1])
    ok("rotation orthonormal", np.allclose(M[:3, :3] @ M[:3, :3].T, np.eye(3)))

    # East-facing camera ~111 m east: forward=east, right=south.
    q = _enu_poses(
        {
            0: {"lat": 20.87, "lon": -105.44, "alt": 30.0, "dir": 0.0},
            1: {"lat": 20.87, "lon": -105.44 + 0.001, "alt": 31.5, "dir": 90.0},
        },
        2,
    )
    # The median of two picks the upper element, so the offset can
    # sit on either view — the invariant is the distance between them.
    E = q[1]
    ok("east offset ~104 m", abs(abs(q[0][0, 3] - E[0, 3]) - 111.2 * np.cos(np.radians(20.87))) < 0.5, (q[0][0, 3], E[0, 3]))
    ok("no north drift", abs(E[1, 3]) < 1e-6 and abs(q[0][1, 3]) < 1e-6, (q[0][1, 3], E[1, 3]))
    ok("alt delta lifts", abs(abs(q[0][2, 3] - E[2, 3]) - 1.5) < 1e-6, (q[0][2, 3], E[2, 3]))
    ok("east-facing forward", np.allclose(E[:3, 2], [1, 0, 0]), E[:3, 2])
    ok("east-facing right", np.allclose(E[:3, 0], [0, -1, 0]), E[:3, 0])

    # Reference-frame rule: no pose on view 0 → no priors at all.
    ok("view 0 missing → {}", _enu_poses({1: {"lat": 0, "lon": 0, "dir": 0}}, 2) == {})
    ok("no dir → {}", _enu_poses({0: {"lat": 0, "lon": 0}}, 1) == {})
    # Wire parser: null alt slot keeps dir distinct; junk rows drop.
    recs = _geo_records([[20.87, -105.44, None, 270.0], None, [91.0, 0], ["x", "y"]])
    ok("wire null-alt dir", recs.get(0, {}).get("dir") == 270.0 and "alt" not in recs.get(0, {}), recs)
    ok("junk rows drop", 1 not in recs and 2 not in recs and 3 not in recs, recs)

    print("selftest " + ("PASS" if not fails else f"{fails} FAILURES"))
    return 1 if fails else 0


def main() -> None:
    if "--selftest" in sys.argv:
        sys.exit(_selftest())
    if STUB:
        print("[mapany] MAPANY_STUB=1 — stub meshes, no model load", flush=True)
    else:
        # Model loads lazily on the first real job — the sidecar comes
        # up cheap, and a box without weights still answers /health
        # honestly (ready:false, stub:true).
        pass
    threading.Thread(target=_worker, daemon=True).start()
    threading.Thread(target=_sweeper, daemon=True).start()
    httpd = HTTPServer((HOST, PORT), Handler)
    print(f"[mapany] http://{HOST}:{PORT}  (model={MODEL}, stub={STUB})", flush=True)
    httpd.serve_forever()


if __name__ == "__main__":
    main()
