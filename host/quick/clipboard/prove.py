#!/usr/bin/env python3
"""prove — the clipboard page's live proofs, against a throwaway thin.

    prove.py --port 4471 [--out DIR]

Run it against a thin whose person is disposable, never the one that holds
the real clipboard. It creates pages named with a fresh run id and uses a
private pasteboard, so the user's clipboard and v1 never see it.

1. round trip: the page projects the same files from clipboard.memex and
   from its copy published into Nina, and swiftc builds clipwatch.
2. hash: `clipwatch b3` equals the thin's own putblob token.
3. capture: clipwatch on a private pasteboard piped into clipd stores
   text, an image and files as data, refuses over-cap items and folders,
   and keeps a concealed clip as metadata only.
4. v1 parity: the same text, concealed and non-text events give the same
   card text through v1's clipboard-loop.py and through clipd.
5. retention: synthetic files against a 300 KiB budget shed the largest
   unpinned clip, keep the pinned one, skip and drop bytes that sit on
   another page (`skip into-nina`), and write the status card.
6. ceiling: one 8 MiB clip stores and the page stays synced.
"""
import base64
import gzip
import json
import os
import struct
import subprocess
import sys
import tempfile
import time
import uuid
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import tangle  # noqa: E402

SECRET = "hunter2-correct-horse-" + uuid.uuid4().hex[:6]
KiB = 1024
RESULTS = {}


def arg(name, default):
    return sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default


PORT = arg("--port", "4471")
OUT = arg("--out", tempfile.mkdtemp(prefix="clip-prove-"))
RUN = uuid.uuid4().hex[:6]
V1 = os.path.expanduser("~/.nina/clipboard/clipboard-loop.py")


def issue(op, args):
    return tangle.issue(PORT, op, args)


def cards(page):
    out, after = [], None
    while True:
        a = {"page": page, "limit": 200}
        if after:
            a["after"] = after
        r = issue("read", a)
        out += r["cards"]
        if not r.get("more"):
            return sorted(out, key=lambda c: (c["y"], c["x"])), r
        after = r["cards"][-1]["id"][:8]


def blob(token, page):
    r = issue("getblob", {"hash": token, "page": page})
    return base64.b64decode(r["data"]), r["from"]


def check(name, ok, detail=""):
    RESULTS[name] = {"ok": bool(ok), "detail": detail}
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}", flush=True)


def png(w, h):
    rows = b"".join(b"\x00" + os.urandom(w * 3) for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def write(path, data):
    with open(path, "wb") as f:
        f.write(data)
    return path


def env(page, **kw):
    e = dict(os.environ, CLIP_PORT=PORT, CLIP_PAGE=page)
    e.update(kw)
    return e


def rules_page(page, rules):
    issue("create", {"name": page + " rules"})
    issue("insert", {"page": page + " rules", "kind": "md",
                     "text": f"rules for the proof\n\n```rules\n{rules}\n```\n"})


def clipd(page, events, *extra):
    issue("create", {"name": page})
    lines = "".join(json.dumps(e) + "\n" for e in events)
    p = subprocess.run([sys.executable, os.path.join(OUT, "clipd.py"), *extra], input=lines,
                       text=True, capture_output=True, env=env(page), timeout=300)
    return p


def b3(path):
    return subprocess.check_output([os.path.join(OUT, "clipwatch"), "b3", path], text=True).strip()


def step1_round_trip():
    a = tangle.tangle(open(os.path.join(HERE, "clipboard.memex")).read())
    tangle.write(a, OUT)
    page = f"clipboard source {RUN}"
    tangle.main(["tangle", "--publish", PORT, page, os.path.join(HERE, "clipboard.memex")])
    b = tangle.tangle(tangle.page_text(PORT, page))
    check("round-trip: page in Nina projects the same files as clipboard.memex", a == b,
          ", ".join(f"{n} {len(s)}B" for n, s in a.items()))
    t = time.time()
    subprocess.check_call(["swiftc", "-O", "-o", os.path.join(OUT, "clipwatch"), os.path.join(OUT, "clipwatch.swift")])
    check("round-trip: swiftc builds the projected clipwatch", True, f"{time.time() - t:.0f}s")


def step2_hash():
    issue("create", {"name": f"hash {RUN}"})
    bad = []
    for n in (1, 64, 1024, 1025, 4097, 100_003, 1_048_583):
        p = write(os.path.join(OUT, f"h{n}"), os.urandom(n))
        tok = issue("putblob", {"page": f"hash {RUN}", "data": base64.b64encode(open(p, "rb").read()).decode()})["token"]
        if tok[5:] != b3(p):
            bad.append(n)
    check("hash: clipwatch b3 equals the thin's putblob token", not bad, f"7 sizes, mismatches {bad}")


def step3_capture():
    page = f"clip {RUN}"
    rules_page(page, "budget 3MiB\nitem-cap 1MiB")
    issue("create", {"name": page})
    board = f"nina-proof-{RUN}"
    spool = os.path.join(OUT, "spool")
    log = open(os.path.join(OUT, "capture-clipd.log"), "w")
    e = env(page, CLIP_PASTEBOARD=board, CLIP_SPOOL=spool)
    watch = subprocess.Popen([os.path.join(OUT, "clipwatch")], stdout=subprocess.PIPE, env=e)
    tee = open(os.path.join(OUT, "capture-events.jsonl"), "w")
    daemon = subprocess.Popen([sys.executable, os.path.join(OUT, "clipd.py")], stdin=subprocess.PIPE,
                              stdout=log, stderr=log, env=e, text=True)
    image = png(96, 64)
    notes = ("the clipboard remembers what the machine forgets\n" * 4000).encode()
    noise = os.urandom(600 * KiB)
    files = {
        "image": write(os.path.join(OUT, "shot.png"), image),
        "notes": write(os.path.join(OUT, "notes.txt"), notes),
        "noise": write(os.path.join(OUT, "noise.bin"), noise),
        "huge": write(os.path.join(OUT, "huge.bin"), os.urandom(5 * 1024 * KiB)),
    }
    os.makedirs(os.path.join(OUT, "a folder"), exist_ok=True)
    puts = [("text", f"proof text {RUN}"), ("concealed", SECRET), ("image", files["image"]),
            ("file", files["notes"]), ("file", files["noise"]), ("file", files["huge"]),
            ("file", os.path.join(OUT, "a folder"))]
    import threading
    def pump():
        for raw in watch.stdout:
            tee.write(raw.decode())
            tee.flush()
            daemon.stdin.write(raw.decode())
            daemon.stdin.flush()
    threading.Thread(target=pump, daemon=True).start()
    time.sleep(1.0)
    for kind, a in puts:
        subprocess.check_call([os.path.join(OUT, "clipwatch"), "put", kind, a], env=e)
        time.sleep(1.5)
    time.sleep(3)
    watch.terminate()
    time.sleep(0.5)
    daemon.stdin.close()
    daemon.wait(timeout=60)
    log.close()
    tee.close()
    cs, raw = cards(page)
    dump = json.dumps(raw)
    texts = [c["text"] for c in cs]
    check("capture: seven pasteboard writes gave seven cards", len(cs) == 7, f"{len(cs)} cards")
    check("capture: text card holds the text", any(f"proof text {RUN}" in t for t in texts))
    conceal = [t for t in texts if "concealed clip" in t]
    events = open(os.path.join(OUT, "capture-events.jsonl")).read()
    check("capture: concealed clip is a metadata card, the secret is nowhere",
          len(conceal) == 1 and SECRET not in dump and SECRET not in events
          and SECRET not in open(os.path.join(OUT, "capture-clipd.log")).read(),
          "secret absent from page JSON, watcher output and clipd log")
    by = {c["props"].get("clip-name"): c for c in cs if (c.get("props") or {}).get("clip-token")}
    img = next((c for c in cs if c["kind"] == "image"), None)
    if img:
        got, frm = blob(img["props"]["clip-token"], page)
        check("capture: image card's blob is the pasteboard PNG, byte for byte", got == image,
              f"{len(got)}B from {frm}, text {img['text'].splitlines()[1][:40]}…")
    else:
        check("capture: image card's blob is the pasteboard PNG, byte for byte", False, "no image card")
    n = by.get("notes.txt.gz")
    if n:
        got, _ = blob(n["props"]["clip-token"], page)
        check("capture: compressible file stored gzipped, gunzips to the original",
              gzip.decompress(got) == notes, f"{len(notes)}B raw -> {len(got)}B stored")
    else:
        check("capture: compressible file stored gzipped, gunzips to the original", False, str(list(by)))
    z = by.get("noise.bin")
    check("capture: incompressible file stored raw",
          bool(z) and blob(z["props"]["clip-token"], page)[0] == noise)
    check("capture: file over the 1 MiB item cap is a note, not data",
          any("huge.bin" in t and "item cap, not stored" in t for t in texts))
    check("capture: folder is a note", any("folders are not stored" in t for t in texts))
    check("capture: spool is empty afterwards", not os.listdir(spool) if os.path.isdir(spool) else True)
    check("capture: the page synced", raw.get("synced") is True, f"synced={raw.get('synced')}")


def step4_v1_parity():
    ts = time.time()
    events = [{"ts": ts, "kind": "text", "chars": 11, "text": f"parity {RUN}"},
              {"ts": ts + 1, "kind": "concealed", "note": "password-manager clip, content not recorded"},
              {"ts": ts + 2, "kind": "nontext", "types": ["public.png", "public.tiff"]},
              {"ts": ts + 3, "kind": "text", "chars": 9000, "truncated": True, "text": "x" * 8192}]
    lines = "".join(json.dumps(e) + "\n" for e in events)
    issue("create", {"name": "clipboard"})
    before = len(cards("clipboard")[0])
    subprocess.run([sys.executable, V1], input=lines, text=True, env=env("clipboard"), check=True, timeout=120)
    v1 = [c["text"] for c in cards("clipboard")[0]][before:]
    page = f"parity {RUN}"
    clipd(page, events)
    v2 = [c["text"] for c in cards(page)[0]]
    check("v1 parity: text, concealed, non-text and truncated cards are identical", v1 == v2,
          f"{len(v1)} v1 cards, {len(v2)} v2 cards")


def step5_retention():
    page = f"ret {RUN}"
    rules_page(page, "budget 300KiB\nitem-cap 200KiB\npin name keep-*\nskip into-nina")
    elsewhere = f"elsewhere {RUN}"
    issue("create", {"name": elsewhere})
    def f(name, size):
        p = write(os.path.join(OUT, name), os.urandom(size))
        return {"path": p, "name": name, "bytes": size, "b3": b3(p)}
    def put_elsewhere(fe):
        tok = issue("putblob", {"page": elsewhere, "data": base64.b64encode(open(fe["path"], "rb").read()).decode()})["token"]
        issue("insert", {"page": elsewhere, "kind": "file", "text": f"{fe['name']}\nfile application/octet-stream {tok}\n"})
    files = [f("keep-a.bin", 120 * KiB), f("big1.bin", 150 * KiB), f("mid.bin", 90 * KiB),
             f("small.bin", 40 * KiB), f("dup.bin", 50 * KiB), f("over.bin", 250 * KiB)]
    put_elsewhere(files[4])   # dup.bin already pasted into Nina
    t = time.time()
    events = [{"ts": t + i, "kind": "files", "app": "com.apple.finder", "files": [fe]} for i, fe in enumerate(files)]
    p = clipd(page, events)
    cs, _ = cards(page)
    live = {c["props"]["clip-name"]: c for c in cs if (c.get("props") or {}).get("clip-token")}
    texts = [c["text"] for c in cs]
    check("retention: over budget, the largest unpinned clip (big1, 150 KiB) is shed",
          "big1.bin" not in live and any("big1.bin" in x and "shed by retention" in x for x in texts),
          f"live {sorted(live)}")
    check("retention: the pinned clip survives", "keep-a.bin" in live)
    check("retention: bytes already on another page are never stored (skip into-nina)",
          "dup.bin" not in live and any("dup.bin" in x and "skip into-nina" in x for x in texts))
    check("retention: over the item cap is a note", any("over.bin" in x and "item cap" in x for x in texts))
    # a later paste into Nina: the clip is stored, then its bytes land elsewhere
    later = f("later.bin", 30 * KiB)
    clipd(page, [{"ts": time.time(), "kind": "files", "files": [later]}])
    put_elsewhere(later)
    sweep = subprocess.run([sys.executable, os.path.join(OUT, "clipd.py"), "sweep"], text=True,
                           capture_output=True, env=env(page), timeout=120)
    rep = json.loads(sweep.stdout)
    cs, _ = cards(page)
    live = {c["props"]["clip-name"]: c for c in cs if (c.get("props") or {}).get("clip-token")}
    check("retention: a sweep drops a stored clip once its bytes reach another page",
          "later.bin" not in live and any(a["verb"] == "drop" for a in rep["actions"]),
          json.dumps(rep["actions"]))
    used = sum(int(c["props"]["clip-bytes"]) for c in live.values())
    check("retention: the page holds no more than its budget", used <= 300 * KiB,
          f"{used // KiB} KiB of 300 KiB in {sorted(live)}")
    shed_hash = files[1]["b3"]
    try:
        _, frm = blob(shed_hash, page)
    except SystemExit:
        frm = "nowhere"
    check("retention: the shed blob left the page state", frm != "page", f"getblob answers from {frm}")
    status = [c for c in cards(page + " rules")[0] if (c.get("props") or {}).get("clip-role") == "status"]
    check("retention: one status card on the rules page", len(status) == 1,
          status[0]["text"].replace("\n", " / ")[:200] if status else "")
    RESULTS["retention-report"] = rep


def step6_ceiling():
    page = f"ceiling {RUN}"
    rules_page(page, "item-cap 8MiB")
    p = write(os.path.join(OUT, "eight.bin"), os.urandom(8 * 1024 * KiB))
    t = time.time()
    clipd(page, [{"ts": time.time(), "kind": "files", "files": [{"path": p, "name": "eight.bin", "bytes": 8 * 1024 * KiB, "b3": b3(p)}]}])
    cs, raw = cards(page)
    ok = any((c.get("props") or {}).get("clip-bytes") == str(8 * 1024 * KiB) for c in cs)
    check("ceiling: an 8 MiB clip stores and the page stays synced", ok and raw.get("synced") is True,
          f"{time.time() - t:.1f}s, synced={raw.get('synced')}")


def main():
    print(f"run {RUN}, out {OUT}, thin :{PORT}")
    st = issue("status", {})
    if st.get("name") in ("macnative",):
        raise SystemExit("prove: refusing the real clipboard thin; start a throwaway thin")
    for step in (step1_round_trip, step2_hash, step3_capture, step4_v1_parity, step5_retention, step6_ceiling):
        try:
            step()
        except Exception as e:
            check(step.__name__, False, f"raised {type(e).__name__}: {e}")
    with open(os.path.join(OUT, "evidence.json"), "w") as f:
        json.dump({"run": RUN, "port": PORT, "results": RESULTS}, f, indent=1)
    bad = [k for k, v in RESULTS.items() if isinstance(v, dict) and v.get("ok") is False]
    print(f"\n{len(RESULTS) - len(bad)} checks passed, {len(bad)} failed; evidence {OUT}/evidence.json")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
