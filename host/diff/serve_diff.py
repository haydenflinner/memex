#!/usr/bin/env python3
# /// script
# requires-python = ">=3.11"
# dependencies = ["mflux", "pillow"]
# ///
"""Warm diffusion companion for the Nina web host — keeps Z-Image loaded.

  cd host/diff && uv run serve_diff.py        # http://127.0.0.1:8767
  DIFF_PORT=8770 DIFF_MODEL=… uv run serve_diff.py

GET  /health    {"ok":true,"service":"diff","model":"…","ready":true}
POST /generate  {"prompt":"…","seed":42,"width":512,"height":512,"steps":9,
                 "image": "data:image/png;base64,…", "image_strength":0.6}
                (image_strength = source persistence: higher keeps more
                 of the init image — 0.9 is a near-copy, ~0.4 restyles)
                → {"ok":true,"png":"<base64>","ms":12345,"model":"…"}

Same wire style as bonsai serve.py, so the web app treats it as one more
local companion (`/__diff` vite proxy in dev). The default model is the
pre-quantized 4-bit mirror — on-the-fly quantization loads fp16 weights
first and gets the process killed under macOS memory pressure.
DIFF_LORA="a.safetensors[:0.8],b.safetensors" bakes style LoRAs at load.
"""

from __future__ import annotations

import base64
import io
import json
import os
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

PORT = int(os.environ.get("DIFF_PORT", "8767"))
HOST = os.environ.get("DIFF_HOST", "127.0.0.1")
MODEL = os.environ.get("DIFF_MODEL", "filipstrand/Z-Image-Turbo-mflux-4bit")
MAX_SIDE = int(os.environ.get("DIFF_MAX_SIDE", "2048"))
MAX_BODY = 16 << 20  # an img2img ink snapshot is well under this

_lock = threading.Lock()
_model = None
_ready = False
_load_err: str | None = None


def _lora_init() -> dict:
    """DIFF_LORA="path[:scale],…" → ZImage kwargs. Baked once at load."""
    spec = os.environ.get("DIFF_LORA", "").strip()
    if not spec:
        return {}
    paths, scales = [], []
    for part in spec.split(","):
        p, _, s = part.strip().rpartition(":")
        if not p:
            continue
        paths.append(p)
        try:
            scales.append(float(s) if s else 1.0)
        except ValueError:
            scales.append(1.0)
    return {"lora_paths": paths, "lora_scales": scales} if paths else {}


def ensure_loaded() -> None:
    global _model, _ready, _load_err
    if _ready:
        return
    with _lock:
        if _ready:
            return
        try:
            t0 = time.time()
            print(f"[diff] loading {MODEL}…", flush=True)
            from mflux.models.z_image.variants.z_image import ZImage

            # Cap the *wired* footprint — the number jetsam judges. The
            # 4-bit model + a generation's working set is ~4.5GB; ~6GB
            # leaves headroom while staying under the kill threshold
            # on a loaded 36GB box. DIFF_MLX_WIRED_GB=0 disables.
            import mlx.core as mx

            wired = float(os.environ.get("DIFF_MLX_WIRED_GB", "6"))
            if wired > 0:
                mx.set_wired_limit(int(wired * (1 << 30)))
            cap = float(os.environ.get("DIFF_MLX_CACHE_GB", "0"))
            if cap > 0:
                mx.metal.set_cache_limit(int(cap * (1 << 30)))
            _model = ZImage(model_path=MODEL, **_lora_init())
            _ready = True
            print(f"[diff] ready in {time.time() - t0:.1f}s", flush=True)
        except Exception as e:
            _load_err = str(e)
            print(f"[diff] load failed: {e}", flush=True)


def _clamp(v, lo, hi, default):
    try:
        return max(lo, min(hi, int(v)))
    except (TypeError, ValueError):
        return default


def _data_url_path(raw: str) -> str | None:
    """A `data:<mime>;base64,…` image (or bare b64) → temp PNG path."""
    s = str(raw or "").strip()
    if not s:
        return None
    b64 = s.partition(",")[2] if s.startswith("data:") else s
    try:
        data = base64.b64decode(b64)
    except Exception:
        return None
    fd, path = tempfile.mkstemp(prefix="diff-src-", suffix=".png")
    os.close(fd)
    Path(path).write_bytes(data)
    return path


def generate(req: dict) -> bytes:
    ensure_loaded()
    if not _ready or _model is None:
        raise RuntimeError(_load_err or "model not ready")
    prompt = str(req.get("prompt") or "").strip()
    if not prompt:
        raise RuntimeError("empty prompt")
    src = _data_url_path(req.get("image") or "")
    try:
        with _lock:
            # mflux rounds non-16-multiple dims down anyway — do it here
            # so the log stays quiet and the math is explicit.
            w = (_clamp(req.get("width"), 64, MAX_SIDE, 512) // 16) * 16
            h = (_clamp(req.get("height"), 64, MAX_SIDE, 512) // 16) * 16
            image = _model.generate_image(
                seed=_clamp(req.get("seed"), 0, 2**32 - 1, 42),
                prompt=prompt,
                num_inference_steps=_clamp(req.get("steps"), 1, 50, 9),
                width=w,
                height=h,
                image_path=src,
                image_strength=(
                    None
                    if req.get("image_strength") is None
                    else max(0.0, min(1.0, float(req["image_strength"])))
                ),
            )
        buf = io.BytesIO()
        image.image.save(buf, format="PNG")
        return buf.getvalue()
    finally:
        # Give the Metal cache back between requests — an idle sidecar
        # holding generation-sized buffers is jetsam bait on 32-36GB
        # boxes (observed SIGTERM'd three times under load/idle).
        try:
            import mlx.core as mx

            mx.clear_cache()
        except Exception:
            pass
        if src:
            try:
                os.unlink(src)
            except OSError:
                pass


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt: str, *args) -> None:
        sys.stderr.write("[diff] " + (fmt % args) + "\n")

    def _json(self, code: int, obj: dict) -> None:
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.send_header("access-control-allow-origin", "*")
        self.end_headers()
        self.wfile.write(body)

    def do_OPTIONS(self) -> None:
        self.send_response(204)
        self.send_header("access-control-allow-origin", "*")
        self.send_header("access-control-allow-methods", "GET, POST, OPTIONS")
        self.send_header("access-control-allow-headers", "content-type")
        self.end_headers()

    def do_GET(self) -> None:
        if self.path.split("?", 1)[0] != "/health":
            return self._json(404, {"ok": False, "error": "not found"})
        self._json(
            200,
            {
                "ok": True,
                "service": "diff",
                "model": MODEL,
                "ready": _ready,
                "busy": _lock.locked(),
                "error": _load_err,
            },
        )

    def do_POST(self) -> None:
        if self.path.split("?", 1)[0] != "/generate":
            return self._json(404, {"ok": False, "error": "not found"})
        n = int(self.headers.get("content-length", "0") or 0)
        if n > MAX_BODY:
            return self._json(413, {"ok": False, "error": "body too large"})
        raw = self.rfile.read(n) if n else b"{}"
        try:
            req = json.loads(raw.decode() or "{}")
        except json.JSONDecodeError:
            return self._json(400, {"ok": False, "error": "bad json"})
        t0 = time.time()
        try:
            png = generate(req)
        except Exception as e:
            return self._json(500, {"ok": False, "error": str(e)[:500]})
        self._json(
            200,
            {
                "ok": True,
                "png": base64.b64encode(png).decode(),
                "ms": int((time.time() - t0) * 1000),
                "model": MODEL,
            },
        )


def main() -> None:
    # Jetsam kills a ~5GB python resident set under pressure on this
    # class of Mac — routine, not a bug. The parent is a supervisor:
    # it owns nothing, just respawns the worker (DIFF_CHILD=1) that
    # holds the model and serves. The browser sees a 502 for ~20s of
    # reload, then the queue flows again.
    if os.environ.get("DIFF_CHILD") != "1":
        import subprocess

        env = dict(os.environ, DIFF_CHILD="1")
        while True:
            rc = subprocess.call([sys.executable, os.path.abspath(__file__)], env=env)
            print(f"[diff] worker exited {rc} — respawning in 2s", flush=True)
            time.sleep(2)
        return
    # Load and serve on ONE thread: MLX streams are thread-bound
    # ("There is no Stream(cpu, 0) in current thread" when a request ran
    # on a different thread than the loader), and a serial accept loop
    # is the GPU FIFO a page of gen cells wants anyway. /health refuses
    # during load — honest "not up yet" for the proxy.
    ensure_loaded()
    httpd = HTTPServer((HOST, PORT), Handler)
    print(f"[diff] http://{HOST}:{PORT}  (model={MODEL})", flush=True)
    httpd.serve_forever()


if __name__ == "__main__":
    main()
