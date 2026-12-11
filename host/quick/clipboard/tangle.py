#!/usr/bin/env python3
"""tangle — project the clipboard page out to its native files.

The page (`clipboard.memex`, or the same text held as cards on a live Nina
page) is the source. Each ```swift or ```python block whose first line is
a file marker (`// file: NAME` or `# file: NAME`) belongs to that file.
Blocks for one file join in page order. A block with no marker is an
illustration and projects nowhere.

    tangle.py clipboard.memex OUTDIR            # from the checked-in page
    tangle.py --thin PORT PAGE OUTDIR         # from a live page via a thin
    tangle.py --publish PORT PAGE clipboard.memex   # put the page into Nina

Prints one line per projected file: sha256, bytes, name. Two projections
of the same text print the same lines, so a diff of the output proves the
round trip.
"""
import hashlib
import json
import os
import re
import sys
import urllib.request

OPEN = re.compile(r"^```(swift|python)\s*$")
CLOSE = re.compile(r"^```\s*$")
MARK = re.compile(r"^(?://|#)\s*file:\s*(\S+)\s*$")


def tangle(text):
    """Page text -> {file name: source}. Raises on an unclosed block."""
    files, order = {}, []
    lines = text.split("\n")
    i = 0
    while i < len(lines):
        if not OPEN.match(lines[i]):
            i += 1
            continue
        start = i
        i += 1
        body = []
        while i < len(lines) and not CLOSE.match(lines[i]):
            body.append(lines[i])
            i += 1
        if i == len(lines):
            raise SystemExit(f"tangle: block at line {start + 1} never closes")
        i += 1
        m = MARK.match(body[0]) if body else None
        if not m:
            continue
        name = m.group(1)
        if name not in files:
            files[name] = []
            order.append(name)
        files[name].append("\n".join(body[1:]))
    return {n: "\n".join(files[n]).rstrip("\n") + "\n" for n in order}


def chapters(text):
    """Split page text into prose cards at `== ` headings (the Nina
    import). Joining the cards with blank lines gives the text back."""
    cards, cur = [], []
    for line in text.split("\n"):
        if line.startswith("== ") and cur:
            cards.append("\n".join(cur).strip("\n"))
            cur = []
        cur.append(line)
    if cur:
        cards.append("\n".join(cur).strip("\n"))
    return [c for c in cards if c.strip()]


def issue(port, op, args):
    tok = open(os.path.expanduser(f"~/.nina/bridge/{port}.token")).read().strip()
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/agent/issue",
        data=json.dumps({"op": op, "args": args}).encode(),
        method="POST",
    )
    req.add_header("x-nina-bridge-token", tok)
    req.add_header("content-type", "application/json")
    with urllib.request.urlopen(req, timeout=30) as r:
        out = json.loads(r.read())
    if not out.get("ok"):
        raise SystemExit(f"tangle: {op} refused: {out.get('error')}")
    return out["result"]


def page_text(port, page):
    """A live page's prose cards, top to bottom, joined like `chapters`
    split them."""
    cards, after = [], None
    while True:
        args = {"page": page, "limit": 200}
        if after:
            args["after"] = after
        r = issue(port, "read", args)
        cards += r["cards"]
        if not r.get("more"):
            break
        after = r["cards"][-1]["id"][:8]
    cards = [c for c in cards if c["kind"] == "prose"]
    cards.sort(key=lambda c: (c["y"], c["x"]))
    return "\n\n".join(c["text"] for c in cards) + "\n"


def write(files, out):
    os.makedirs(out, exist_ok=True)
    for name, src in files.items():
        data = src.encode()
        with open(os.path.join(out, name), "wb") as f:
            f.write(data)
        print(f"{hashlib.sha256(data).hexdigest()}  {len(data):6d}  {name}")


def main(argv):
    if argv[1:2] == ["--thin"]:
        port, page, out = argv[2:5]
        write(tangle(page_text(port, page)), out)
    elif argv[1:2] == ["--publish"]:
        port, page, path = argv[2:5]
        text = open(path).read()
        issue(port, "create", {"name": page})
        prev = None
        for c in chapters(text):
            args = {"page": page, "kind": "prose", "text": c}
            if prev:
                args["after"] = prev
            prev = issue(port, "insert", args)["id"]
        print(f"published {len(chapters(text))} cards to {page!r}")
    elif len(argv) == 3:
        write(tangle(open(argv[1]).read()), argv[2])
    else:
        print(__doc__, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
