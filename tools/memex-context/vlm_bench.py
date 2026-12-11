#!/usr/bin/env python3
"""Time a local MLX vision model on screen frames: one line of context each.

  ~/code/bonsai2/.venv/bin/python vlm_bench.py MODEL_DIR_OR_HF_ID img1.jpg img2.jpg ...

Prints one JSON line per image (latency, tokens, peak GPU memory) and the
model's one-line description. Runs fully local: mlx_vlm loads weights from
disk (or the local Hugging Face cache). No network call is made after load.
"""

from __future__ import annotations

import json
import resource
import sys
import time

import mlx.core as mx
from mlx_vlm import generate, load
from mlx_vlm.prompt_utils import apply_chat_template
from mlx_vlm.utils import load_config

PROMPT = (
    "This is a screenshot of a computer screen. In one short line (under 20 words), "
    "say what the person is doing: the app, the task, and the subject. No preamble."
)


def peak_gb() -> float:
    fn = getattr(mx, "get_peak_memory", None) or mx.metal.get_peak_memory
    return round(fn() / 1e9, 2)


def main() -> None:
    model_id, images = sys.argv[1], sys.argv[2:]
    max_tokens = 40
    t0 = time.time()
    model, processor = load(model_id)
    config = load_config(model_id)
    load_s = round(time.time() - t0, 2)
    print(json.dumps({"model": model_id, "load_s": load_s, "peak_gb_after_load": peak_gb()}), flush=True)
    prompt = apply_chat_template(processor, config, PROMPT, num_images=1)
    # Warm-up on the first image so kernel compilation is not counted.
    generate(model, processor, prompt, [images[0]], max_tokens=4, temperature=0.0, verbose=False)
    for img in images:
        t = time.time()
        r = generate(model, processor, prompt, [img], max_tokens=max_tokens, temperature=0.0, verbose=False)
        wall = round(time.time() - t, 3)
        text = r if isinstance(r, str) else r.text
        row = {"image": img.rsplit("/", 1)[-1], "wall_s": wall}
        for k in ("prompt_tokens", "generation_tokens", "prompt_tps", "generation_tps"):
            v = getattr(r, k, None)
            if v is not None:
                row[k] = round(v, 1) if isinstance(v, float) else v
        row["peak_gb"] = peak_gb()
        row["text"] = " ".join(text.split())
        print(json.dumps(row), flush=True)
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1e9  # bytes on macOS
    print(json.dumps({"max_rss_gb": round(rss, 2)}), flush=True)


if __name__ == "__main__":
    main()
